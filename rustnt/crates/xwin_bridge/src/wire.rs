use alloc::string::{String, ToString};

use crate::{Hwnd, PixelPayload, SurfaceDescriptor};

pub const DEFAULT_APP_ID: &str = "rustnt.win32";
/// Fallback output name used only by unit tests when topology has not been queried yet.
pub const DEFAULT_OUTPUT_NAME: &str = "eDP-1";

pub fn format_surface_key(hwnd: Hwnd) -> String {
    let mut s = String::from("rustnt-");
    s.push_str(&hwnd.to_string());
    s
}

pub struct SceneWindow<'a> {
    pub descriptor: &'a SurfaceDescriptor,
    pub payload: &'a PixelPayload,
    pub creation_sequence: u64,
}

pub struct CommitSceneParams<'a> {
    pub output_name: &'a str,
    pub client_id: u64,
    pub scene_epoch: u64,
    pub scene_generation: u64,
    pub creation_sequence: u64,
    pub focused: bool,
    pub descriptor: &'a SurfaceDescriptor,
    pub payload: &'a PixelPayload,
}

pub struct MultiCommitSceneParams<'a> {
    pub output_name: &'a str,
    pub client_id: u64,
    pub scene_epoch: u64,
    pub scene_generation: u64,
    pub focused_surface_key: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XwinEvent {
    SceneCommitted {
        commit_id: u64,
        surface_count: usize,
    },
    FramePresented {
        commit_id: u64,
        timestamp: u64,
        refresh_ns: u32,
        seq: u64,
        flags: u32,
    },
    Rejected {
        reason: String,
    },
    RelativePointerMotion {
        surface_id: String,
        dx: i32,
        dy: i32,
        timestamp: u64,
    },
}

fn write_json_escaped(out: &mut String, s: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let b = c as u8;
                out.push_str("\\u00");
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0xf) as usize] as char);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Encodes a single-line JSON `IpcEnvelope` carrying `DisplayCommand::CommitScene`
/// with one or more windows/apps matching `TUFF-Xwin`'s `waybroker-common/src/ipc.rs`.
pub fn encode_commit_scene_multi_line(
    params: &MultiCommitSceneParams<'_>,
    windows: &[SceneWindow<'_>],
) -> String {
    let mut out = String::new();
    out.push_str("{\"source\":\"compd\",\"destination\":\"displayd\",\"kind\":{\"kind\":\"display-command\",\"payload\":{\"op\":\"commit-scene\",\"target\":{\"type\":\"output\",\"name\":");
    write_json_escaped(&mut out, params.output_name);
    out.push_str("},\"focus\":");
    if let Some(focus_id) = params.focused_surface_key {
        out.push_str("{\"type\":\"surface\",\"id\":");
        write_json_escaped(&mut out, focus_id);
        out.push('}');
    } else {
        out.push_str("{\"type\":\"none\"}");
    }

    out.push_str(",\"surfaces\":[");
    for (idx, w) in windows.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let d = w.descriptor;
        let p = w.payload;
        out.push_str("{\"id\":");
        write_json_escaped(&mut out, &d.surface_key);
        out.push_str(",\"app_id\":");
        write_json_escaped(&mut out, &d.app_id);
        out.push_str(",\"placement\":{\"x\":");
        out.push_str(&d.x.to_string());
        out.push_str(",\"y\":");
        out.push_str(&d.y.to_string());
        out.push_str(",\"width\":");
        out.push_str(&d.width.to_string());
        out.push_str(",\"height\":");
        out.push_str(&d.height.to_string());
        out.push_str(",\"z\":");
        out.push_str(&d.z.to_string());
        out.push_str(",\"visible\":");
        out.push_str(if d.visible { "true" } else { "false" });
        out.push_str("},\"buffer_generation\":");
        out.push_str(&p.generation.to_string());
        out.push_str(",\"pixel_transport\":{\"client_id\":");
        out.push_str(&params.client_id.to_string());
        out.push_str(",\"surface_id\":");
        write_json_escaped(&mut out, &d.surface_key);
        out.push_str(",\"buffer_generation\":");
        out.push_str(&p.generation.to_string());
        out.push_str(",\"scene_generation\":");
        out.push_str(&params.scene_generation.to_string());
        out.push_str("},\"layer_class\":0,\"creation_sequence\":");
        out.push_str(&w.creation_sequence.to_string());
        out.push('}');
    }

    out.push_str("],\"pixel_payloads\":[");
    for (idx, w) in windows.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let d = w.descriptor;
        let p = w.payload;
        out.push_str("{\"handle\":{\"client_id\":");
        out.push_str(&params.client_id.to_string());
        out.push_str(",\"surface_id\":");
        write_json_escaped(&mut out, &d.surface_key);
        out.push_str(",\"buffer_generation\":");
        out.push_str(&p.generation.to_string());
        out.push_str(",\"scene_generation\":");
        out.push_str(&params.scene_generation.to_string());
        out.push_str("},\"pixels\":[");
        for (i, b) in p.pixels.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&b.to_string());
        }
        out.push_str("],\"width\":");
        out.push_str(&p.width.to_string());
        out.push_str(",\"height\":");
        out.push_str(&p.height.to_string());
        out.push_str(",\"stride\":");
        out.push_str(&p.stride.to_string());
        out.push_str(",\"format\":");
        out.push_str(&p.format.to_string());
        out.push('}');
    }

    out.push_str("],\"scene_epoch\":");
    out.push_str(&params.scene_epoch.to_string());
    out.push_str(",\"scene_generation\":");
    out.push_str(&params.scene_generation.to_string());
    out.push_str("}}}");
    out
}

/// Encodes a single-window `CommitScene` message (convenience wrapper).
pub fn encode_commit_scene_line(params: &CommitSceneParams<'_>) -> String {
    let multi = MultiCommitSceneParams {
        output_name: params.output_name,
        client_id: params.client_id,
        scene_epoch: params.scene_epoch,
        scene_generation: params.scene_generation,
        focused_surface_key: if params.focused {
            Some(params.descriptor.surface_key.as_str())
        } else {
            None
        },
    };
    let windows = [SceneWindow {
        descriptor: params.descriptor,
        payload: params.payload,
        creation_sequence: params.creation_sequence,
    }];
    encode_commit_scene_multi_line(&multi, &windows)
}

/// Requests the live output inventory from `displayd` (avoids hardcoding `eDP-1`).
pub fn encode_enumerate_outputs_line() -> String {
    String::from(
        "{\"source\":\"compd\",\"destination\":\"displayd\",\"kind\":{\"kind\":\"display-command\",\"payload\":{\"op\":\"enumerate-outputs\"}}}",
    )
}

/// Requests the live output topology from `displayd`.
pub fn encode_get_output_topology_line() -> String {
    String::from(
        "{\"source\":\"compd\",\"destination\":\"displayd\",\"kind\":{\"kind\":\"display-command\",\"payload\":{\"op\":\"get-output-topology\"}}}",
    )
}

/// Requests `waylandd` to inject relative pointer motion for the given surface.
pub fn encode_inject_relative_pointer_motion_line(
    surface_id: &str,
    dx: i32,
    dy: i32,
    timestamp: u64,
) -> String {
    let mut out = String::from(
        "{\"source\":\"displayd\",\"destination\":\"waylandd\",\"kind\":{\"kind\":\"wayland-command\",\"payload\":{\"op\":\"inject-relative-pointer-motion\",\"surface_id\":",
    );
    write_json_escaped(&mut out, surface_id);
    out.push_str(",\"dx\":");
    out.push_str(&dx.to_string());
    out.push_str(",\"dy\":");
    out.push_str(&dy.to_string());
    out.push_str(",\"dx_unaccel\":");
    out.push_str(&dx.to_string());
    out.push_str(",\"dy_unaccel\":");
    out.push_str(&dy.to_string());
    out.push_str(",\"timestamp\":");
    out.push_str(&timestamp.to_string());
    out.push_str("}}}");
    out
}

fn find_json_str<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut needle = String::with_capacity(key.len() + 3);
    needle.push('"');
    needle.push_str(key);
    needle.push_str("\":\"");
    let start = line.find(needle.as_str())? + needle.len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn find_json_u64(line: &str, key: &str) -> Option<u64> {
    let mut needle = String::with_capacity(key.len() + 3);
    needle.push('"');
    needle.push_str(key);
    needle.push_str("\":");
    let start = line.find(needle.as_str())? + needle.len();
    let rest = line[start..].trim_start();
    let len = rest
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if len == 0 {
        return None;
    }
    rest[..len].parse::<u64>().ok()
}

fn find_json_i32(line: &str, key: &str) -> Option<i32> {
    let mut needle = String::with_capacity(key.len() + 3);
    needle.push('"');
    needle.push_str(key);
    needle.push_str("\":");
    let start = line.find(needle.as_str())? + needle.len();
    let rest = line[start..].trim_start();
    let mut idx = 0usize;
    if rest.as_bytes().get(idx) == Some(&b'-') {
        idx += 1;
    }
    let digits = rest[idx..]
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digits == 0 {
        return None;
    }
    rest[..idx + digits].parse::<i32>().ok()
}

/// Parses a subset of `TUFF-Xwin` `DisplayEvent` / `WaylandEvent` single-line JSON messages.
pub fn parse_xwin_event_line(line: &str) -> Option<XwinEvent> {
    let op = find_json_str(line, "op")?;
    match op {
        "scene-committed" => Some(XwinEvent::SceneCommitted {
            commit_id: find_json_u64(line, "commit_id")?,
            surface_count: find_json_u64(line, "surface_count")? as usize,
        }),
        "frame-presented" => Some(XwinEvent::FramePresented {
            commit_id: find_json_u64(line, "commit_id")?,
            timestamp: find_json_u64(line, "timestamp")?,
            refresh_ns: find_json_u64(line, "refresh_ns")? as u32,
            seq: find_json_u64(line, "seq")?,
            flags: find_json_u64(line, "flags")? as u32,
        }),
        "rejected" => Some(XwinEvent::Rejected {
            reason: find_json_str(line, "reason")?.to_string(),
        }),
        "relative-pointer-motion" => Some(XwinEvent::RelativePointerMotion {
            surface_id: find_json_str(line, "surface_id")?.to_string(),
            dx: find_json_i32(line, "dx")?,
            dy: find_json_i32(line, "dy")?,
            timestamp: find_json_u64(line, "timestamp")?,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn surface_key_deterministic() {
        assert_eq!(format_surface_key(7), "rustnt-7");
        assert_eq!(format_surface_key(7), format_surface_key(7));
        assert_eq!(format_surface_key(0), "rustnt-0");
    }

    #[test]
    fn encode_commit_scene_single_line_contract() {
        let descriptor = SurfaceDescriptor {
            surface_key: format_surface_key(7),
            app_id: DEFAULT_APP_ID.to_string(),
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            z: 0,
            visible: true,
        };
        let payload = PixelPayload {
            width: 1,
            height: 1,
            stride: 4,
            format: crate::PIXEL_FORMAT_XRGB8888,
            generation: 3,
            pixels: vec![1, 2, 3, 4],
        };
        let params = CommitSceneParams {
            output_name: DEFAULT_OUTPUT_NAME,
            client_id: 1,
            scene_epoch: 1,
            scene_generation: 3,
            creation_sequence: 1,
            focused: false,
            descriptor: &descriptor,
            payload: &payload,
        };
        let line = encode_commit_scene_line(&params);
        assert!(!line.contains('\n'));
        assert!(!line.contains('\r'));
        assert!(line.contains("commit-scene"));
        assert!(line.contains("compd"));
        assert!(line.contains("displayd"));
        assert!(line.contains("eDP-1"));
        assert!(line.contains("rustnt-7"));
        assert!(line.contains("\"format\":1"));
        assert!(line.contains("\"pixels\":[1,2,3,4]"));
        assert!(line.contains("\"scene_generation\":3"));
        assert!(line.contains("\"type\":\"none\""));
        assert_eq!(
            line.bytes().filter(|&b| b == b'{').count(),
            line.bytes().filter(|&b| b == b'}').count()
        );
    }

    #[test]
    fn encode_commit_scene_multi_windows() {
        let d1 = SurfaceDescriptor {
            surface_key: format_surface_key(1),
            app_id: String::from("app.one"),
            x: 10,
            y: 20,
            width: 1,
            height: 1,
            z: 0,
            visible: true,
        };
        let d2 = SurfaceDescriptor {
            surface_key: format_surface_key(2),
            app_id: String::from("app.two"),
            x: 100,
            y: 50,
            width: 1,
            height: 1,
            z: 1,
            visible: true,
        };
        let p = PixelPayload {
            width: 1,
            height: 1,
            stride: 4,
            format: crate::PIXEL_FORMAT_XRGB8888,
            generation: 2,
            pixels: vec![0xFF, 0xFF, 0xFF, 0],
        };
        let multi = MultiCommitSceneParams {
            output_name: "HDMI-A-1",
            client_id: 9,
            scene_epoch: 1,
            scene_generation: 2,
            focused_surface_key: Some("rustnt-2"),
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
        assert!(line.contains("\"name\":\"HDMI-A-1\""));
        assert!(line.contains("\"id\":\"rustnt-1\""));
        assert!(line.contains("\"id\":\"rustnt-2\""));
        assert!(line.contains("\"app_id\":\"app.one\""));
        assert!(line.contains("\"app_id\":\"app.two\""));
        assert!(line.contains("\"focus\":{\"type\":\"surface\",\"id\":\"rustnt-2\"}"));
        assert_eq!(
            line.bytes().filter(|&b| b == b'{').count(),
            line.bytes().filter(|&b| b == b'}').count()
        );
    }

    #[test]
    fn parse_xwin_events() {
        let committed = r#"{"source":"displayd","destination":"compd","kind":{"kind":"display-event","payload":{"op":"scene-committed","target":{"type":"output","name":"HDMI-A-1"},"focus":{"type":"none"},"surface_count":2,"commit_id":42}}}"#;
        assert_eq!(
            parse_xwin_event_line(committed),
            Some(XwinEvent::SceneCommitted {
                commit_id: 42,
                surface_count: 2
            })
        );
        let presented = r#"{"source":"displayd","destination":"compd","kind":{"kind":"display-event","payload":{"op":"frame-presented","commit_id":42,"timestamp":1234,"refresh_ns":16666666,"seq":5,"flags":0}}}"#;
        assert_eq!(
            parse_xwin_event_line(presented),
            Some(XwinEvent::FramePresented {
                commit_id: 42,
                timestamp: 1234,
                refresh_ns: 16666666,
                seq: 5,
                flags: 0
            })
        );
        let motion = r#"{"source":"waylandd","destination":"compd","kind":{"kind":"wayland-event","payload":{"op":"relative-pointer-motion","surface_id":"rustnt-2","dx":-4,"dy":12,"dx_unaccel":-4,"dy_unaccel":12,"timestamp":99}}}"#;
        assert_eq!(
            parse_xwin_event_line(motion),
            Some(XwinEvent::RelativePointerMotion {
                surface_id: String::from("rustnt-2"),
                dx: -4,
                dy: 12,
                timestamp: 99
            })
        );
        let rejected = r#"{"source":"displayd","destination":"compd","kind":{"kind":"display-event","payload":{"op":"rejected","reason":"StaleGeneration"}}}"#;
        assert_eq!(
            parse_xwin_event_line(rejected),
            Some(XwinEvent::Rejected {
                reason: String::from("StaleGeneration")
            })
        );
    }

    #[test]
    fn json_escape_handles_quotes_and_newlines() {
        let mut out = String::new();
        write_json_escaped(&mut out, "a\"b\\c\nd\re\tf\x01g");
        assert_eq!(out, "\"a\\\"b\\\\c\\nd\\re\\tf\\u0001g\"");
    }
}
