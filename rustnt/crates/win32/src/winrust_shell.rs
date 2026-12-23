use super::{GdiCommand, Win32Gui};
use alloc::collections::BTreeMap;
use alloc::string::String;
use rustnt_xwin_bridge::{Hwnd, WindowMessageKind, WindowRect, XwinAdapter};

pub type Hdc = u64;
pub type Hgdio = u64;
pub type Atom = u16;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GdiObject {
    SolidBrush { color: u32 },
    CompatibleBitmap { width: u32, height: u32 },
    Font { height: i32 },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DcState {
    pub hwnd: Option<Hwnd>,
    pub selected_object: Option<Hgdio>,
    pub bk_transparent: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WindowMeta {
    pub class_atom: Atom,
    pub rect: WindowRect,
    pub visible: bool,
    pub iconic: bool,
}

pub struct WinRustShellSurface {
    pub gui: Win32Gui,
    classes: BTreeMap<String, Atom>,
    windows: BTreeMap<Hwnd, WindowMeta>,
    timers: BTreeMap<(Hwnd, u64), u32>,
    dcs: BTreeMap<Hdc, DcState>,
    gdi_objects: BTreeMap<Hgdio, GdiObject>,
    foreground: Option<Hwnd>,
    next_atom: Atom,
    next_handle: u64,
    pub screen_width: i32,
    pub screen_height: i32,
}

impl WinRustShellSurface {
    pub fn new(screen_width: i32, screen_height: i32) -> Self {
        Self {
            gui: Win32Gui::new(),
            classes: BTreeMap::new(),
            windows: BTreeMap::new(),
            timers: BTreeMap::new(),
            dcs: BTreeMap::new(),
            gdi_objects: BTreeMap::new(),
            foreground: None,
            next_atom: 0xC000,
            next_handle: 1,
            screen_width,
            screen_height,
        }
    }

    pub fn register_class(&mut self, name: &str) -> Atom {
        let key: String = name.chars().map(|c| c.to_ascii_lowercase()).collect();
        if let Some(&atom) = self.classes.get(&key) {
            return atom;
        }
        let atom = self.next_atom;
        self.next_atom = self.next_atom.saturating_add(1);
        self.classes.insert(key, atom);
        atom
    }

    pub fn create_window_ex(
        &mut self,
        adapter: &mut dyn XwinAdapter,
        class_name: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> Option<Hwnd> {
        let key: String = class_name.chars().map(|c| c.to_ascii_lowercase()).collect();
        let class_atom = *self.classes.get(&key)?;
        let rect = WindowRect {
            x,
            y,
            width,
            height,
        };
        let hwnd = self.gui.create_window(adapter, rect)?;
        self.windows.insert(
            hwnd,
            WindowMeta {
                class_atom,
                rect,
                visible: false,
                iconic: false,
            },
        );
        Some(hwnd)
    }

    pub fn destroy_window(&mut self, adapter: &mut dyn XwinAdapter, hwnd: Hwnd) -> bool {
        let ok = self.gui.destroy_window(adapter, hwnd);
        if ok {
            self.windows.remove(&hwnd);
            self.timers.retain(|(h, _), _| *h != hwnd);
            if self.foreground == Some(hwnd) {
                self.foreground = None;
            }
        }
        ok
    }

    pub fn is_window(&self, hwnd: Hwnd) -> bool {
        self.windows.contains_key(&hwnd)
    }

    pub fn show_window(&mut self, hwnd: Hwnd, visible: bool) -> bool {
        if let Some(meta) = self.windows.get_mut(&hwnd) {
            meta.visible = visible;
            true
        } else {
            false
        }
    }

    pub fn is_window_visible(&self, hwnd: Hwnd) -> bool {
        self.windows.get(&hwnd).map(|m| m.visible).unwrap_or(false)
    }

    pub fn is_iconic(&self, hwnd: Hwnd) -> bool {
        self.windows.get(&hwnd).map(|m| m.iconic).unwrap_or(false)
    }

    pub fn set_window_pos(&mut self, hwnd: Hwnd, x: i32, y: i32, width: u32, height: u32) -> bool {
        if let Some(meta) = self.windows.get_mut(&hwnd) {
            meta.rect = WindowRect {
                x,
                y,
                width,
                height,
            };
            true
        } else {
            false
        }
    }

    pub fn get_window_rect(&self, hwnd: Hwnd) -> Option<WindowRect> {
        self.windows.get(&hwnd).map(|m| m.rect)
    }

    pub fn get_client_rect(&self, hwnd: Hwnd) -> Option<WindowRect> {
        self.windows.get(&hwnd).map(|m| WindowRect {
            x: 0,
            y: 0,
            width: m.rect.width,
            height: m.rect.height,
        })
    }

    pub fn invalidate_rect(&mut self, hwnd: Hwnd) -> bool {
        if !self.is_window(hwnd) {
            return false;
        }
        self.gui
            .post_message(hwnd, WindowMessageKind::Paint)
            .is_some()
    }

    pub fn set_timer(&mut self, hwnd: Hwnd, id: u64, elapse_ms: u32) -> bool {
        if !self.is_window(hwnd) || elapse_ms == 0 {
            return false;
        }
        self.timers.insert((hwnd, id), elapse_ms);
        true
    }

    pub fn kill_timer(&mut self, hwnd: Hwnd, id: u64) -> bool {
        self.timers.remove(&(hwnd, id)).is_some()
    }

    pub fn set_foreground_window(&mut self, hwnd: Hwnd) -> bool {
        if !self.is_window(hwnd) {
            return false;
        }
        self.foreground = Some(hwnd);
        true
    }

    pub fn get_foreground_window(&self) -> Option<Hwnd> {
        self.foreground
    }

    pub fn get_system_metrics(&self, index: i32) -> i32 {
        match index {
            0 => self.screen_width,
            1 => self.screen_height,
            _ => 0,
        }
    }

    pub fn create_compatible_dc(&mut self, hwnd: Option<Hwnd>) -> Hdc {
        let hdc = self.next_handle;
        self.next_handle = self.next_handle.saturating_add(1);
        self.dcs.insert(
            hdc,
            DcState {
                hwnd,
                selected_object: None,
                bk_transparent: false,
            },
        );
        hdc
    }

    pub fn delete_dc(&mut self, hdc: Hdc) -> bool {
        self.dcs.remove(&hdc).is_some()
    }

    pub fn create_solid_brush(&mut self, color: u32) -> Hgdio {
        let obj = self.next_handle;
        self.next_handle = self.next_handle.saturating_add(1);
        self.gdi_objects
            .insert(obj, GdiObject::SolidBrush { color });
        obj
    }

    pub fn create_compatible_bitmap(&mut self, width: u32, height: u32) -> Hgdio {
        let obj = self.next_handle;
        self.next_handle = self.next_handle.saturating_add(1);
        self.gdi_objects
            .insert(obj, GdiObject::CompatibleBitmap { width, height });
        obj
    }

    pub fn create_font(&mut self, height: i32) -> Hgdio {
        let obj = self.next_handle;
        self.next_handle = self.next_handle.saturating_add(1);
        self.gdi_objects.insert(obj, GdiObject::Font { height });
        obj
    }

    pub fn select_object(&mut self, hdc: Hdc, obj: Hgdio) -> Option<Hgdio> {
        if !self.dcs.contains_key(&hdc) || !self.gdi_objects.contains_key(&obj) {
            return None;
        }
        let state = self.dcs.get_mut(&hdc).unwrap();
        let prev = state.selected_object;
        state.selected_object = Some(obj);
        prev
    }

    pub fn delete_object(&mut self, obj: Hgdio) -> bool {
        if self.dcs.values().any(|dc| dc.selected_object == Some(obj)) {
            return false;
        }
        self.gdi_objects.remove(&obj).is_some()
    }

    pub fn set_bk_mode(&mut self, hdc: Hdc, transparent: bool) -> bool {
        if let Some(state) = self.dcs.get_mut(&hdc) {
            state.bk_transparent = transparent;
            true
        } else {
            false
        }
    }

    pub fn fill_rect_cmd(
        &mut self,
        hwnd: Hwnd,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        color: u32,
    ) -> bool {
        self.gui
            .gdi_submit(hwnd, GdiCommand::FillRect { x, y, w, h, color })
    }
}

impl Default for WinRustShellSurface {
    fn default() -> Self {
        Self::new(1920, 1080)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_xwin_bridge::MockXwinAdapter;

    #[test]
    fn winrust_class_window_show_pos_rect_lifecycle() {
        let mut adapter = MockXwinAdapter::default();
        let mut shell = WinRustShellSurface::default();
        let atom1 = shell.register_class("MyClass");
        let atom2 = shell.register_class("myclass");
        assert_eq!(atom1, atom2);
        assert!(shell
            .create_window_ex(&mut adapter, "Unregistered", 0, 0, 10, 10)
            .is_none());
        let hwnd = shell
            .create_window_ex(&mut adapter, "MyClass", 10, 20, 300, 200)
            .expect("window");
        assert!(shell.is_window(hwnd));
        assert!(!shell.is_window_visible(hwnd));
        assert!(!shell.is_iconic(hwnd));
        assert_eq!(
            shell.get_window_rect(hwnd),
            Some(WindowRect {
                x: 10,
                y: 20,
                width: 300,
                height: 200
            })
        );
        assert_eq!(
            shell.get_client_rect(hwnd),
            Some(WindowRect {
                x: 0,
                y: 0,
                width: 300,
                height: 200
            })
        );
        assert!(shell.show_window(hwnd, true));
        assert!(shell.is_window_visible(hwnd));
        assert!(shell.set_window_pos(hwnd, 5, 6, 100, 50));
        assert_eq!(
            shell.get_window_rect(hwnd),
            Some(WindowRect {
                x: 5,
                y: 6,
                width: 100,
                height: 50
            })
        );
        assert!(shell.invalidate_rect(hwnd));
        assert!(shell.destroy_window(&mut adapter, hwnd));
        assert!(!shell.is_window(hwnd));
        assert_eq!(shell.get_window_rect(hwnd), None);
    }

    #[test]
    fn winrust_gdi_dc_brush_select_delete_symmetry() {
        let mut shell = WinRustShellSurface::default();
        let hdc = shell.create_compatible_dc(None);
        let brush = shell.create_solid_brush(0xFF0000);
        let bitmap = shell.create_compatible_bitmap(64, 64);
        let font = shell.create_font(16);
        assert_eq!(shell.select_object(hdc, brush), None);
        assert_eq!(shell.select_object(hdc, bitmap), Some(brush));
        assert!(!shell.delete_object(bitmap));
        assert!(shell.set_bk_mode(hdc, true));
        assert!(!shell.set_bk_mode(9999, true));
        assert_eq!(shell.select_object(hdc, font), Some(bitmap));
        assert!(shell.delete_object(bitmap));
        assert!(shell.delete_object(brush));
        assert!(shell.delete_dc(hdc));
        assert!(!shell.delete_dc(hdc));
        assert!(shell.delete_object(font));
    }

    #[test]
    fn winrust_timer_set_kill_and_cleanup_on_destroy() {
        let mut adapter = MockXwinAdapter::default();
        let mut shell = WinRustShellSurface::default();
        shell.register_class("TimerClass");
        let hwnd = shell
            .create_window_ex(&mut adapter, "TimerClass", 0, 0, 100, 100)
            .expect("window");
        assert!(!shell.set_timer(hwnd, 1, 0));
        assert!(shell.set_timer(hwnd, 1, 100));
        assert!(shell.set_timer(hwnd, 2, 200));
        assert!(shell.kill_timer(hwnd, 1));
        assert!(!shell.kill_timer(hwnd, 1));
        assert!(shell.set_timer(hwnd, 1, 100));
        assert!(shell.destroy_window(&mut adapter, hwnd));
        assert!(!shell.kill_timer(hwnd, 1));
        assert!(!shell.kill_timer(hwnd, 2));
    }

    #[test]
    fn winrust_system_metrics_and_foreground() {
        let mut adapter = MockXwinAdapter::default();
        let mut shell = WinRustShellSurface::default();
        assert_eq!(shell.get_system_metrics(0), 1920);
        assert_eq!(shell.get_system_metrics(1), 1080);
        assert_eq!(shell.get_system_metrics(99), 0);
        assert_eq!(shell.get_foreground_window(), None);
        shell.register_class("FgClass");
        let hwnd = shell
            .create_window_ex(&mut adapter, "FgClass", 0, 0, 10, 10)
            .expect("window");
        assert!(shell.set_foreground_window(hwnd));
        assert_eq!(shell.get_foreground_window(), Some(hwnd));
        assert!(shell.destroy_window(&mut adapter, hwnd));
        assert_eq!(shell.get_foreground_window(), None);
    }
}
