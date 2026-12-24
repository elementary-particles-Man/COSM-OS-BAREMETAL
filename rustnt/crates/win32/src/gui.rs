use alloc::collections::BTreeMap;
use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use rustnt_abi::STATUS_INVALID_HANDLE;
use rustnt_ntdll::rtl_nt_status_to_dos_error;
use rustnt_xwin_bridge::{
    Hwnd, MockXwinAdapter, PixelPayload, SurfaceDescriptor, WindowManager, WindowMessage,
    WindowMessageKind, WindowRect, XwinAdapter,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GdiCommand {
    Clear(u32),
    FillRect {
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        color: u32,
    },
    DrawText {
        x: i32,
        y: i32,
        color: u32,
    },
}

pub struct Win32Gui {
    pub wm: WindowManager,
    pub paint_queues: BTreeMap<Hwnd, Vec<GdiCommand>>,
    pub paint_generations: BTreeMap<Hwnd, u64>,
    pub last_error: u32,
}

impl fmt::Debug for Win32Gui {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Win32Gui")
            .field("paint_queues", &self.paint_queues)
            .field("last_error", &self.last_error)
            .finish()
    }
}

impl Win32Gui {
    pub fn new() -> Self {
        Self {
            wm: WindowManager::new(),
            paint_queues: BTreeMap::new(),
            paint_generations: BTreeMap::new(),
            last_error: 0,
        }
    }

    pub fn create_window(
        &mut self,
        adapter: &mut dyn XwinAdapter,
        rect: WindowRect,
    ) -> Option<Hwnd> {
        match self.wm.create_window(adapter, rect) {
            Ok(hwnd) => {
                self.paint_queues.insert(hwnd, Vec::new());
                Some(hwnd)
            }
            Err(status) => {
                self.last_error = rtl_nt_status_to_dos_error(status);
                None
            }
        }
    }

    pub fn destroy_window(&mut self, adapter: &mut dyn XwinAdapter, hwnd: Hwnd) -> bool {
        match self.wm.destroy_window(adapter, hwnd) {
            Ok(()) => {
                self.paint_queues.remove(&hwnd);
                self.paint_generations.remove(&hwnd);
                true
            }
            Err(status) => {
                self.last_error = rtl_nt_status_to_dos_error(status);
                false
            }
        }
    }

    pub fn set_focus(&mut self, hwnd: Hwnd) -> bool {
        match self.wm.set_focus(hwnd) {
            Ok(()) => true,
            Err(status) => {
                self.last_error = rtl_nt_status_to_dos_error(status);
                false
            }
        }
    }

    pub fn post_message(&mut self, hwnd: Hwnd, kind: WindowMessageKind) -> Option<u64> {
        match self.wm.post_message(hwnd, kind) {
            Ok(seq) => Some(seq),
            Err(status) => {
                self.last_error = rtl_nt_status_to_dos_error(status);
                None
            }
        }
    }

    pub fn get_message(&mut self, hwnd: Hwnd) -> Option<WindowMessage> {
        match self.wm.pop_message(hwnd) {
            Ok(msg) => msg,
            Err(status) => {
                self.last_error = rtl_nt_status_to_dos_error(status);
                None
            }
        }
    }

    pub fn begin_paint(&mut self, hwnd: Hwnd) -> bool {
        match self.wm.post_message(hwnd, WindowMessageKind::Paint) {
            Ok(_) => {
                self.paint_queues.insert(hwnd, Vec::new());
                true
            }
            Err(status) => {
                self.last_error = rtl_nt_status_to_dos_error(status);
                false
            }
        }
    }

    pub fn gdi_submit(&mut self, hwnd: Hwnd, cmd: GdiCommand) -> bool {
        match self.paint_queues.get_mut(&hwnd) {
            Some(queue) => {
                queue.push(cmd);
                true
            }
            None => {
                self.paint_queues.insert(hwnd, Vec::new());
                self.paint_queues.get_mut(&hwnd).unwrap().push(cmd);
                true
            }
        }
    }

    pub fn end_paint(&mut self, adapter: &mut dyn XwinAdapter, hwnd: Hwnd) -> bool {
        match self.wm.present(adapter, hwnd) {
            Ok(()) => {
                self.paint_queues.remove(&hwnd);
                true
            }
            Err(status) => {
                self.last_error = rtl_nt_status_to_dos_error(status);
                false
            }
        }
    }

    /// Commit the queued paint commands as one logical frame through the
    /// mock Xwin adapter, then consume the asynchronous presentation event.
    /// Returns the commit_id on success. The paint queue is only cleared
    /// after the frame is committed and presented.
    pub fn end_paint_frame(&mut self, adapter: &mut MockXwinAdapter, hwnd: Hwnd) -> Option<u64> {
        let entry = self.wm.windows.get(&hwnd)?;
        if !entry.alive {
            self.last_error = rtl_nt_status_to_dos_error(STATUS_INVALID_HANDLE);
            return None;
        }
        let rect = entry.rect;
        let generation = self
            .paint_generations
            .get(&hwnd)
            .copied()
            .unwrap_or(0)
            .saturating_add(1);
        let descriptor = SurfaceDescriptor {
            surface_key: format!("hwnd:{}", hwnd),
            app_id: "rustnt-win32".into(),
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
            z: 0,
            visible: true,
        };
        let pixels = vec![0u8; (rect.width as usize) * (rect.height as usize) * 4];
        let payload = PixelPayload {
            width: rect.width,
            height: rect.height,
            stride: rect.width * 4,
            format: 1,
            generation,
            pixels,
        };
        match adapter.commit_frame(entry.surface_id, &descriptor, &payload) {
            Ok(commit_id) => {
                let presented = adapter.poll_presented();
                if presented.is_none() || presented.unwrap().commit_id != commit_id {
                    return None;
                }
                self.paint_generations.insert(hwnd, generation);
                self.paint_queues.remove(&hwnd);
                Some(commit_id)
            }
            Err(status) => {
                self.last_error = rtl_nt_status_to_dos_error(status);
                None
            }
        }
    }

    pub fn get_last_error(&self) -> u32 {
        self.last_error
    }
}

impl Default for Win32Gui {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_xwin_bridge::MockXwinAdapter;

    #[test]
    fn win32_gui_create_focus_paint_present_destroy() {
        let mut gui = Win32Gui::new();
        let mut adapter = MockXwinAdapter::default();
        let rect = WindowRect {
            x: 0,
            y: 0,
            width: 640,
            height: 480,
        };
        let hwnd = gui
            .create_window(&mut adapter, rect)
            .expect("create_window");
        assert!(gui.set_focus(hwnd));
        assert!(gui.begin_paint(hwnd));
        assert!(gui.gdi_submit(hwnd, GdiCommand::Clear(0x00000000)));
        assert!(gui.gdi_submit(
            hwnd,
            GdiCommand::FillRect {
                x: 10,
                y: 10,
                w: 100,
                h: 50,
                color: 0x00FF0000,
            }
        ));
        assert!(gui.gdi_submit(
            hwnd,
            GdiCommand::DrawText {
                x: 20,
                y: 20,
                color: 0x00FFFFFF,
            }
        ));
        assert_eq!(gui.paint_queues.get(&hwnd).map(|q| q.len()), Some(3));
        assert!(gui.end_paint(&mut adapter, hwnd));
        assert!(!gui.paint_queues.contains_key(&hwnd));
        assert!(gui.destroy_window(&mut adapter, hwnd));
        assert_eq!(gui.get_last_error(), 0);
    }

    #[test]
    fn win32_gui_end_paint_frame_commits_and_releases() {
        let mut gui = Win32Gui::new();
        let mut adapter = MockXwinAdapter::new();
        let rect = WindowRect {
            x: 0,
            y: 0,
            width: 4,
            height: 4,
        };
        let hwnd = gui.create_window(&mut adapter, rect).expect("create");
        assert!(gui.begin_paint(hwnd));
        assert!(gui.gdi_submit(hwnd, GdiCommand::Clear(0)));
        assert_eq!(gui.end_paint_frame(&mut adapter, hwnd), Some(1));
        assert!(!gui.paint_queues.contains_key(&hwnd));
        assert_eq!(gui.paint_generations.get(&hwnd), Some(&1));
        assert!(gui.begin_paint(hwnd));
        assert_eq!(gui.end_paint_frame(&mut adapter, hwnd), Some(2));
        assert!(gui.destroy_window(&mut adapter, hwnd));
        assert!(!gui.paint_generations.contains_key(&hwnd));
        assert!(gui.end_paint_frame(&mut adapter, hwnd).is_none());
    }

    #[test]
    fn win32_gui_stale_hwnd_rejected() {
        let mut gui = Win32Gui::new();
        let mut adapter = MockXwinAdapter::default();
        let rect = WindowRect {
            x: 0,
            y: 0,
            width: 320,
            height: 240,
        };
        let hwnd = gui
            .create_window(&mut adapter, rect)
            .expect("create_window");
        assert!(gui.destroy_window(&mut adapter, hwnd));
        assert!(!gui.set_focus(hwnd));
        assert!(gui.get_last_error() != 0);
        assert!(gui.post_message(hwnd, WindowMessageKind::Close).is_none());
        assert!(gui.get_last_error() != 0);
        assert!(gui.get_message(hwnd).is_none());
    }

    #[test]
    fn win32_gui_message_queue_fifo() {
        let mut gui = Win32Gui::new();
        let mut adapter = MockXwinAdapter::default();
        let rect = WindowRect {
            x: 0,
            y: 0,
            width: 320,
            height: 240,
        };
        let hwnd = gui
            .create_window(&mut adapter, rect)
            .expect("create_window");
        let seq1 = gui
            .post_message(hwnd, WindowMessageKind::KeyDown(65))
            .expect("post KeyDown");
        let seq2 = gui
            .post_message(hwnd, WindowMessageKind::PointerMove(10, 20))
            .expect("post PointerMove");
        assert!(seq1 < seq2);
        let created = gui.get_message(hwnd).expect("create message");
        assert_eq!(created.kind, WindowMessageKind::Create);
        let first = gui.get_message(hwnd).expect("first message");
        assert_eq!(first.hwnd, hwnd);
        assert_eq!(first.seq, seq1);
        assert_eq!(first.kind, WindowMessageKind::KeyDown(65));
        let second = gui.get_message(hwnd).expect("second message");
        assert_eq!(second.hwnd, hwnd);
        assert_eq!(second.seq, seq2);
        assert_eq!(second.kind, WindowMessageKind::PointerMove(10, 20));
        assert!(gui.get_message(hwnd).is_none());
        assert!(gui.destroy_window(&mut adapter, hwnd));
    }
}
