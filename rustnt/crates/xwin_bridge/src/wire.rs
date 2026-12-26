use alloc::string::{String, ToString};

use crate::{Hwnd, PixelPayload, SurfaceDescriptor};

pub const DEFAULT_APP_ID: &str = "rustnt.win32";
pub const DEFAULT_OUTPUT_NAME: &str = "eDP-1";

pub fn format_surface_key(hwnd: Hwnd) -> String {
    let mut s = String::from("rustnt-");
    s.push_str(&hwnd.to_string());
    s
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
/// matching the `TUFF-Xwin` (`waybroker-common/src/ipc.rs`) wire contract.
pub fn encode_commit_scene_line(params: &CommitSceneParams<'_>) -> String {
    let d = params.descriptor;
    let p = params.payload;
    let mut out = String::new();

    out.push_str("{\"source\":\"compd\",\"destination\":\"displayd\",\"kind\":{\"kind\":\"display-command\",\"payload\":{\"op\":\"commit-scene\",\"target\":{\"type\":\"output\",\"name\":");
    write_json_escaped(&mut out, params.output_name);
    out.push_str("},\"focus\":");
    if params.focused {
        out.push_str("{\"type\":\"surface\",\"id\":");
        write_json_escaped(&mut out, &d.surface_key);
        out.push('}');
    } else {
        out.push_str("{\"type\":\"none\"}");
    }
    out.push_str(",\"surfaces\":[{\"id\":");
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
    out.push_str(&params.creation_sequence.to_string());
    out.push_str("}],\"pixel_payloads\":[{\"handle\":{\"client_id\":");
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
    out.push_str("}],\"scene_epoch\":");
    out.push_str(&params.scene_epoch.to_string());
    out.push_str(",\"scene_generation\":");
    out.push_str(&params.scene_generation.to_string());
    out.push_str("}}}");

    out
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
    fn json_escape_handles_quotes_and_newlines() {
        let mut out = String::new();
        write_json_escaped(&mut out, "a\"b\\c\nd\re\tf\x01g");
        assert_eq!(out, "\"a\\\"b\\\\c\\nd\\re\\tf\\u0001g\"");
    }
}
