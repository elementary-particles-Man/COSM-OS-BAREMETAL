use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

use rustnt_xwin_bridge::{parse_xwin_event_line, XwinEvent};

/// Host-side Linux Unix socket transport for `TUFF-Xwin` (`Waybroker`).
/// Kept outside the `rustnt` `#![no_std]` workspace so core crates stay pure `no_std + alloc`.
pub struct UnixXwinTransport {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl UnixXwinTransport {
    pub fn connect(socket_path: impl AsRef<Path>) -> io::Result<Self> {
        let writer = UnixStream::connect(socket_path)?;
        let reader = BufReader::new(writer.try_clone()?);
        Ok(Self { reader, writer })
    }

    pub fn send_line(&mut self, json_line: &str) -> io::Result<()> {
        if json_line.contains('\n') || json_line.contains('\r') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "IPC line must not contain embedded newlines",
            ));
        }
        self.writer.write_all(json_line.as_bytes())?;
        self.writer.write_all(b"\n")?;
        self.writer.flush()
    }

    pub fn recv_line(&mut self) -> io::Result<String> {
        let mut line = String::new();
        let n = self.reader.read_line(&mut line)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Xwin socket closed",
            ));
        }
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        Ok(line)
    }

    pub fn recv_event(&mut self) -> io::Result<Option<XwinEvent>> {
        let line = self.recv_line()?;
        Ok(parse_xwin_event_line(&line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::thread;

    use rustnt_xwin_bridge::{
        encode_commit_scene_multi_line, encode_enumerate_outputs_line,
        encode_get_output_topology_line, encode_inject_relative_pointer_motion_line,
        format_surface_key, MockXwinAdapter, MultiCommitSceneParams, PixelPayload, SceneWindow,
        SurfaceDescriptor, WindowManager, WindowMessageKind, WindowRect, PIXEL_FORMAT_XRGB8888,
    };

    #[test]
    fn unix_socket_multi_window_commit_present_input_destroy() {
        let pid = std::process::id();
        let sock_path = std::env::temp_dir().join(format!("rustnt-xwin-test-{pid}.sock"));
        let _ = std::fs::remove_file(&sock_path);
        let listener = UnixListener::bind(&sock_path).unwrap();

        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;

            // 1. Expect enumerate-outputs
            let mut l1 = String::new();
            reader.read_line(&mut l1).unwrap();
            assert!(l1.contains("\"op\":\"enumerate-outputs\""));

            // 2. Expect get-output-topology
            let mut l2 = String::new();
            reader.read_line(&mut l2).unwrap();
            assert!(l2.contains("\"op\":\"get-output-topology\""));

            // 3. Expect multi-window commit-scene on dynamic output name
            let mut l3 = String::new();
            reader.read_line(&mut l3).unwrap();
            assert!(l3.contains("\"op\":\"commit-scene\""));
            assert!(l3.contains("\"name\":\"DP-2\""));
            assert!(l3.contains("\"id\":\"rustnt-1\""));
            assert!(l3.contains("\"id\":\"rustnt-2\""));

            // Respond SceneCommitted + FramePresented + RelativePointerMotion
            writeln!(
                writer,
                "{{\"source\":\"displayd\",\"destination\":\"compd\",\"kind\":{{\"kind\":\"display-event\",\"payload\":{{\"op\":\"scene-committed\",\"target\":{{\"type\":\"output\",\"name\":\"DP-2\"}},\"focus\":{{\"type\":\"surface\",\"id\":\"rustnt-2\"}},\"surface_count\":2,\"commit_id\":101}}}}}}"
            )
            .unwrap();
            writeln!(
                writer,
                "{{\"source\":\"displayd\",\"destination\":\"compd\",\"kind\":{{\"kind\":\"display-event\",\"payload\":{{\"op\":\"frame-presented\",\"commit_id\":101,\"timestamp\":5000,\"refresh_ns\":16666666,\"seq\":1,\"flags\":0}}}}}}"
            )
            .unwrap();
            writeln!(
                writer,
                "{{\"source\":\"waylandd\",\"destination\":\"compd\",\"kind\":{{\"kind\":\"wayland-event\",\"payload\":{{\"op\":\"relative-pointer-motion\",\"surface_id\":\"rustnt-2\",\"dx\":7,\"dy\":-3,\"dx_unaccel\":7,\"dy_unaccel\":-3,\"timestamp\":5010}}}}}}"
            )
            .unwrap();
            writer.flush().unwrap();

            // 4. Expect pointer injection echo
            let mut l4 = String::new();
            reader.read_line(&mut l4).unwrap();
            assert!(l4.contains("\"op\":\"inject-relative-pointer-motion\""));
            assert!(l4.contains("\"surface_id\":\"rustnt-2\""));
        });

        let mut client = UnixXwinTransport::connect(&sock_path).unwrap();
        let mut adapter = MockXwinAdapter::new();
        let mut wm = WindowManager::new();
        let w1 = wm
            .create_window(&mut adapter, WindowRect::new(0, 0, 1, 1))
            .unwrap();
        let w2 = wm
            .create_window(&mut adapter, WindowRect::new(10, 10, 1, 1))
            .unwrap();

        client.send_line(&encode_enumerate_outputs_line()).unwrap();
        client.send_line(&encode_get_output_topology_line()).unwrap();

        let d1 = SurfaceDescriptor {
            surface_key: format_surface_key(w1),
            app_id: String::from("rustnt.app1"),
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            z: 0,
            visible: true,
        };
        let d2 = SurfaceDescriptor {
            surface_key: format_surface_key(w2),
            app_id: String::from("rustnt.app2"),
            x: 10,
            y: 10,
            width: 1,
            height: 1,
            z: 1,
            visible: true,
        };
        let p = PixelPayload {
            width: 1,
            height: 1,
            stride: 4,
            format: PIXEL_FORMAT_XRGB8888,
            generation: 1,
            pixels: vec![0xE8, 0xEE, 0xF5, 0],
        };
        let multi = MultiCommitSceneParams {
            output_name: "DP-2",
            client_id: 1,
            scene_epoch: 1,
            scene_generation: 1,
            focused_surface_key: Some(&d2.surface_key),
        };
        let line = encode_commit_scene_multi_line(
            &multi,
            &[
                SceneWindow {
                    descriptor: &d1,
                    payload: &p,
                    creation_sequence: 1,
                },
                SceneWindow {
                    descriptor: &d2,
                    payload: &p,
                    creation_sequence: 2,
                },
            ],
        );
        client.send_line(&line).unwrap();

        assert_eq!(
            client.recv_event().unwrap(),
            Some(XwinEvent::SceneCommitted {
                commit_id: 101,
                surface_count: 2
            })
        );
        assert_eq!(
            client.recv_event().unwrap(),
            Some(XwinEvent::FramePresented {
                commit_id: 101,
                timestamp: 5000,
                refresh_ns: 16666666,
                seq: 1,
                flags: 0
            })
        );
        let input_ev = client.recv_event().unwrap();
        assert_eq!(
            input_ev,
            Some(XwinEvent::RelativePointerMotion {
                surface_id: format_surface_key(w2),
                dx: 7,
                dy: -3,
                timestamp: 5010
            })
        );
        if let Some(XwinEvent::RelativePointerMotion { dx, dy, .. }) = input_ev {
            wm.post_message(w2, WindowMessageKind::PointerMove(dx, dy))
                .unwrap();
        }
        client
            .send_line(&encode_inject_relative_pointer_motion_line(
                &d2.surface_key,
                7,
                -3,
                5010,
            ))
            .unwrap();

        wm.destroy_window(&mut adapter, w1).unwrap();
        wm.destroy_window(&mut adapter, w2).unwrap();
        assert_eq!(adapter.surface_count(), 0);

        server.join().unwrap();
        let _ = std::fs::remove_file(&sock_path);
    }
}
