#![no_std]
extern crate alloc;

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

use rustnt_abi::{NtStatus, STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER};
#[allow(unused_imports)]
use rustnt_pal as _;

pub mod wire;
pub use wire::*;

pub type Hwnd = u64;
pub type SurfaceId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WindowRect {
    pub fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMessageKind {
    Create,
    Destroy,
    Paint,
    Close,
    FocusGained,
    FocusLost,
    KeyDown(u32),
    KeyUp(u32),
    PointerMove(i32, i32),
    PointerButton(u32, bool),
    ClipboardUpdate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowMessage {
    pub hwnd: Hwnd,
    pub seq: u64,
    pub kind: WindowMessageKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowEntry {
    pub hwnd: Hwnd,
    pub surface_id: SurfaceId,
    pub rect: WindowRect,
    pub focused: bool,
    pub alive: bool,
    pub queue: VecDeque<WindowMessage>,
}

pub trait XwinAdapter {
    fn create_surface(&mut self, rect: WindowRect) -> Result<SurfaceId, NtStatus>;
    fn destroy_surface(&mut self, surface_id: SurfaceId) -> Result<(), NtStatus>;
    fn present(&mut self, surface_id: SurfaceId) -> Result<(), NtStatus>;
}

// Logical frame layer for the real Xwin (Waybroker) contract, Mock-only.
// Real transport (Unix socket JSON) is deliberately not implemented here.
// Surface identity stays the internal u64; `surface_key` is the string id
// the real DisplayCommand would carry, recorded for correspondence checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceDescriptor {
    pub surface_key: alloc::string::String,
    pub app_id: alloc::string::String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub z: i32,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixelPayload {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: u32,
    pub generation: u64,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FramePresented {
    pub commit_id: u64,
    pub surface_key: alloc::string::String,
    pub generation: u64,
}

pub const PIXEL_FORMAT_XRGB8888: u32 = 1;
pub const PIXEL_FORMAT_ARGB8888: u32 = 0;
/// Xwin-side rejection (not an NTSTATUS): payload generation is stale.
pub const STATUS_STALE_GENERATION: NtStatus = -1073741821;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MockXwinAdapter {
    pub surfaces: BTreeMap<SurfaceId, (WindowRect, u64)>,
    pub next_surface: u64,
    pub frames: BTreeMap<SurfaceId, u64>,
    pub presented: VecDeque<FramePresented>,
    pub next_commit: u64,
}

impl MockXwinAdapter {
    pub fn new() -> Self {
        Self {
            surfaces: BTreeMap::new(),
            next_surface: 1,
            frames: BTreeMap::new(),
            presented: VecDeque::new(),
            next_commit: 1,
        }
    }

    /// Commit a logical frame. Rejects stale (non-increasing) generations and
    /// pixel payloads whose size does not match width*height*4 (XRGB8888/ARGB8888).
    pub fn commit_frame(
        &mut self,
        surface_id: SurfaceId,
        descriptor: &SurfaceDescriptor,
        payload: &PixelPayload,
    ) -> Result<u64, NtStatus> {
        if !self.surfaces.contains_key(&surface_id) {
            return Err(STATUS_INVALID_HANDLE);
        }
        let expected = (payload.width as usize)
            .saturating_mul(payload.height as usize)
            .saturating_mul(4);
        if payload.pixels.len() != expected || payload.stride < payload.width * 4 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let last = self.frames.get(&surface_id).copied().unwrap_or(0);
        if payload.generation <= last {
            return Err(STATUS_STALE_GENERATION);
        }
        self.frames.insert(surface_id, payload.generation);
        let commit_id = self.next_commit;
        self.next_commit += 1;
        self.presented.push_back(FramePresented {
            commit_id,
            surface_key: descriptor.surface_key.clone(),
            generation: payload.generation,
        });
        Ok(commit_id)
    }

    pub fn poll_presented(&mut self) -> Option<FramePresented> {
        self.presented.pop_front()
    }

    pub fn present_count(&self, surface_id: SurfaceId) -> Option<u64> {
        self.surfaces.get(&surface_id).map(|(_, count)| *count)
    }

    pub fn surface_count(&self) -> usize {
        self.surfaces.len()
    }
}

impl XwinAdapter for MockXwinAdapter {
    fn create_surface(&mut self, rect: WindowRect) -> Result<SurfaceId, NtStatus> {
        let id = self.next_surface;
        self.next_surface += 1;
        self.surfaces.insert(id, (rect, 0));
        Ok(id)
    }

    fn destroy_surface(&mut self, surface_id: SurfaceId) -> Result<(), NtStatus> {
        match self.surfaces.remove(&surface_id) {
            Some(_) => {
                self.frames.remove(&surface_id);
                Ok(())
            }
            None => Err(STATUS_INVALID_HANDLE),
        }
    }

    fn present(&mut self, surface_id: SurfaceId) -> Result<(), NtStatus> {
        match self.surfaces.get_mut(&surface_id) {
            Some((_, count)) => {
                *count += 1;
                Ok(())
            }
            None => Err(STATUS_INVALID_HANDLE),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowManager {
    pub windows: BTreeMap<Hwnd, WindowEntry>,
    pub next_hwnd: u64,
    pub next_seq: u64,
    pub focused: Option<Hwnd>,
}

impl WindowManager {
    pub fn new() -> Self {
        Self {
            windows: BTreeMap::new(),
            next_hwnd: 1,
            next_seq: 1,
            focused: None,
        }
    }

    fn next_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        seq
    }

    fn enqueue(&mut self, hwnd: Hwnd, kind: WindowMessageKind) -> Result<u64, NtStatus> {
        let seq = self.next_seq();
        let entry = self.windows.get_mut(&hwnd).ok_or(STATUS_INVALID_HANDLE)?;
        if !entry.alive {
            return Err(STATUS_INVALID_HANDLE);
        }
        entry.queue.push_back(WindowMessage { hwnd, seq, kind });
        Ok(seq)
    }

    pub fn create_window(
        &mut self,
        adapter: &mut dyn XwinAdapter,
        rect: WindowRect,
    ) -> Result<Hwnd, NtStatus> {
        let surface_id = adapter.create_surface(rect)?;
        let hwnd = self.next_hwnd;
        self.next_hwnd += 1;
        let entry = WindowEntry {
            hwnd,
            surface_id,
            rect,
            focused: false,
            alive: true,
            queue: VecDeque::new(),
        };
        self.windows.insert(hwnd, entry);
        self.enqueue(hwnd, WindowMessageKind::Create)?;
        Ok(hwnd)
    }

    pub fn destroy_window(
        &mut self,
        adapter: &mut dyn XwinAdapter,
        hwnd: Hwnd,
    ) -> Result<(), NtStatus> {
        let surface_id = match self.windows.get(&hwnd) {
            Some(entry) if entry.alive => entry.surface_id,
            _ => return Err(STATUS_INVALID_HANDLE),
        };
        adapter.destroy_surface(surface_id)?;
        let seq = self.next_seq();
        let entry = self.windows.get_mut(&hwnd).ok_or(STATUS_INVALID_HANDLE)?;
        entry.alive = false;
        entry.focused = false;
        if self.focused == Some(hwnd) {
            self.focused = None;
        }
        entry.queue.push_back(WindowMessage {
            hwnd,
            seq,
            kind: WindowMessageKind::Destroy,
        });
        Ok(())
    }

    pub fn post_message(&mut self, hwnd: Hwnd, kind: WindowMessageKind) -> Result<u64, NtStatus> {
        self.enqueue(hwnd, kind)
    }

    pub fn pop_message(&mut self, hwnd: Hwnd) -> Result<Option<WindowMessage>, NtStatus> {
        let entry = self.windows.get_mut(&hwnd).ok_or(STATUS_INVALID_HANDLE)?;
        if !entry.alive {
            return Err(STATUS_INVALID_HANDLE);
        }
        Ok(entry.queue.pop_front())
    }

    pub fn present(&mut self, adapter: &mut dyn XwinAdapter, hwnd: Hwnd) -> Result<(), NtStatus> {
        let surface_id = match self.windows.get(&hwnd) {
            Some(entry) if entry.alive => entry.surface_id,
            _ => return Err(STATUS_INVALID_HANDLE),
        };
        adapter.present(surface_id)
    }

    pub fn set_focus(&mut self, hwnd: Hwnd) -> Result<(), NtStatus> {
        let entry = self.windows.get(&hwnd).ok_or(STATUS_INVALID_HANDLE)?;
        if !entry.alive {
            return Err(STATUS_INVALID_HANDLE);
        }
        if self.focused == Some(hwnd) {
            return Ok(());
        }
        let previous = self.focused;
        if let Some(prev_hwnd) = previous {
            if prev_hwnd != hwnd {
                let prev_alive = self
                    .windows
                    .get(&prev_hwnd)
                    .map(|e| e.alive)
                    .unwrap_or(false);
                if prev_alive {
                    let seq = self.next_seq();
                    if let Some(prev_entry) = self.windows.get_mut(&prev_hwnd) {
                        prev_entry.focused = false;
                        prev_entry.queue.push_back(WindowMessage {
                            hwnd: prev_hwnd,
                            seq,
                            kind: WindowMessageKind::FocusLost,
                        });
                    }
                }
            }
        }
        self.focused = Some(hwnd);
        let seq = self.next_seq();
        let entry = self.windows.get_mut(&hwnd).ok_or(STATUS_INVALID_HANDLE)?;
        entry.focused = true;
        entry.queue.push_back(WindowMessage {
            hwnd,
            seq,
            kind: WindowMessageKind::FocusGained,
        });
        Ok(())
    }

    pub fn is_alive(&self, hwnd: Hwnd) -> bool {
        self.windows.get(&hwnd).map(|e| e.alive).unwrap_or(false)
    }

    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    pub fn queue_len(&self, hwnd: Hwnd) -> Option<usize> {
        self.windows.get(&hwnd).map(|e| e.queue.len())
    }

    pub fn queued_messages(&self, hwnd: Hwnd) -> Vec<WindowMessage> {
        self.windows
            .get(&hwnd)
            .map(|e| e.queue.iter().copied().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn rect() -> WindowRect {
        WindowRect::new(10, 20, 800, 600)
    }

    #[test]
    fn window_create_present_destroy_lifecycle() {
        let mut adapter = MockXwinAdapter::new();
        let mut wm = WindowManager::new();
        let hwnd = wm.create_window(&mut adapter, rect()).unwrap();
        assert_eq!(hwnd, 1);
        assert!(wm.is_alive(hwnd));
        assert_eq!(adapter.surface_count(), 1);
        let entry = wm.windows.get(&hwnd).unwrap();
        assert_eq!(entry.surface_id, 1);
        assert_eq!(entry.rect, rect());
        assert!(entry.alive);
        assert_eq!(entry.queue.len(), 1);
        assert_eq!(entry.queue[0].kind, WindowMessageKind::Create);
        assert_eq!(entry.queue[0].hwnd, hwnd);

        wm.present(&mut adapter, hwnd).unwrap();
        wm.present(&mut adapter, hwnd).unwrap();
        assert_eq!(adapter.present_count(1), Some(2));

        wm.destroy_window(&mut adapter, hwnd).unwrap();
        assert!(!wm.is_alive(hwnd));
        assert_eq!(adapter.surface_count(), 0);
        let entry = wm.windows.get(&hwnd).unwrap();
        assert!(!entry.alive);
        assert_eq!(entry.queue.len(), 2);
        assert_eq!(entry.queue[1].kind, WindowMessageKind::Destroy);
    }

    #[test]
    fn post_and_pop_message_fifo() {
        let mut adapter = MockXwinAdapter::new();
        let mut wm = WindowManager::new();
        let hwnd = wm.create_window(&mut adapter, rect()).unwrap();
        let seq1 = wm
            .post_message(hwnd, WindowMessageKind::KeyDown(65))
            .unwrap();
        let seq2 = wm
            .post_message(hwnd, WindowMessageKind::PointerMove(3, 4))
            .unwrap();
        assert!(seq2 > seq1);
        let first = wm.pop_message(hwnd).unwrap().unwrap();
        assert_eq!(first.kind, WindowMessageKind::Create);
        let second = wm.pop_message(hwnd).unwrap().unwrap();
        assert_eq!(second.kind, WindowMessageKind::KeyDown(65));
        assert_eq!(second.seq, seq1);
        let third = wm.pop_message(hwnd).unwrap().unwrap();
        assert_eq!(third.kind, WindowMessageKind::PointerMove(3, 4));
        assert_eq!(third.seq, seq2);
        assert!(wm.pop_message(hwnd).unwrap().is_none());
    }

    #[test]
    fn focus_transition_ordering() {
        let mut adapter = MockXwinAdapter::new();
        let mut wm = WindowManager::new();
        let a = wm.create_window(&mut adapter, rect()).unwrap();
        let b = wm.create_window(&mut adapter, rect()).unwrap();

        wm.set_focus(a).unwrap();
        assert_eq!(wm.focused, Some(a));
        assert!(wm.windows.get(&a).unwrap().focused);

        wm.set_focus(b).unwrap();
        assert_eq!(wm.focused, Some(b));
        assert!(!wm.windows.get(&a).unwrap().focused);
        assert!(wm.windows.get(&b).unwrap().focused);

        let a_kinds: Vec<WindowMessageKind> =
            wm.queued_messages(a).iter().map(|m| m.kind).collect();
        assert_eq!(
            a_kinds,
            vec![
                WindowMessageKind::Create,
                WindowMessageKind::FocusGained,
                WindowMessageKind::FocusLost,
            ]
        );
        let b_kinds: Vec<WindowMessageKind> =
            wm.queued_messages(b).iter().map(|m| m.kind).collect();
        assert_eq!(
            b_kinds,
            vec![WindowMessageKind::Create, WindowMessageKind::FocusGained]
        );

        // FocusLost for a was enqueued before FocusGained for b.
        let a_last_seq = wm.queued_messages(a).last().unwrap().seq;
        let b_last_seq = wm.queued_messages(b).last().unwrap().seq;
        assert!(a_last_seq < b_last_seq);
    }

    #[test]
    fn stale_hwnd_rejected_after_destroy() {
        let mut adapter = MockXwinAdapter::new();
        let mut wm = WindowManager::new();
        let hwnd = wm.create_window(&mut adapter, rect()).unwrap();
        wm.destroy_window(&mut adapter, hwnd).unwrap();

        assert!(wm.post_message(hwnd, WindowMessageKind::Paint).is_err());
        assert!(wm.pop_message(hwnd).is_err());
        assert!(wm.present(&mut adapter, hwnd).is_err());
        assert!(wm.set_focus(hwnd).is_err());
        assert!(wm.destroy_window(&mut adapter, hwnd).is_err());
        assert!(wm.post_message(9999, WindowMessageKind::Paint).is_err());
        assert!(wm.pop_message(9999).is_err());
    }

    #[test]
    fn logical_frame_rejects_stale_generation_and_bad_pixels() {
        let mut adapter = MockXwinAdapter::new();
        let id = adapter.create_surface(rect()).unwrap();
        let desc = SurfaceDescriptor {
            surface_key: "surf-1".into(),
            app_id: "test".into(),
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            z: 0,
            visible: true,
        };
        let payload = PixelPayload {
            width: 2,
            height: 2,
            stride: 8,
            format: PIXEL_FORMAT_XRGB8888,
            generation: 1,
            pixels: vec![0u8; 16],
        };
        assert_eq!(adapter.commit_frame(id, &desc, &payload).unwrap(), 1);
        // Same generation is stale.
        assert_eq!(
            adapter.commit_frame(id, &desc, &payload).unwrap_err(),
            STATUS_STALE_GENERATION
        );
        // Wrong pixel count rejected.
        let mut bad = payload.clone();
        bad.generation = 2;
        bad.pixels = vec![0u8; 15];
        assert!(adapter.commit_frame(id, &desc, &bad).is_err());
        // Async presentation is distinct from commit acceptance.
        assert_eq!(adapter.poll_presented().unwrap().commit_id, 1);
        assert!(adapter.poll_presented().is_none());
    }

    #[test]
    fn default_and_mock_adapter() {
        let wm = WindowManager::default();
        assert_eq!(wm.window_count(), 0);
        let mut adapter = MockXwinAdapter::default();
        let id = adapter.create_surface(rect()).unwrap();
        assert_eq!(id, 0);
        assert!(adapter.destroy_surface(id).is_ok());
        assert!(adapter.destroy_surface(id).is_err());
        assert!(adapter.present(id).is_err());
    }
}
