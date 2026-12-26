#![no_std]
#![no_main]

use core::arch::asm;
use core::ffi::c_void;
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicU32, AtomicU8, Ordering};

static EXIT_BASE: AtomicU8 = AtomicU8::new(0x17);
static LAST_ERROR: AtomicU32 = AtomicU32::new(0);

static PE_RELOC: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/reloc_test.exe");
static PE_TLS: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/tls_test.exe");
static PE_IAT: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/iat_test.exe");
static PE_WIN_CON: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/hello_win.exe");

const STD_OUTPUT_HANDLE: i32 = -11;
const STD_OUTPUT_TOKEN: u64 = 0x1001;
const IMAGE_CAP: usize = 0x10000;
const IMAGE_PAGES: usize = IMAGE_CAP / 0x1000;

fn serial_putc(b: u8) {
    unsafe {
        asm!(
            "out dx, al",
            in("dx") 0x3F8u16,
            in("al") b,
            options(nostack, preserves_flags)
        );
    }
}

fn serial_print(s: &str) {
    for &b in s.as_bytes() {
        serial_putc(b);
    }
}

fn qemu_exit(val: u8) -> ! {
    unsafe {
        asm!(
            "out dx, al",
            in("dx") 0xF4u16,
            in("al") val,
            options(nostack, preserves_flags)
        );
    }
    loop {
        unsafe { asm!("hlt", options(nostack)) }
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    serial_print("UEFI PANIC\n");
    qemu_exit(0x2F);
}

#[no_mangle]
pub extern "win64" fn k32_set_last_error(code: u32) {
    LAST_ERROR.store(code, Ordering::SeqCst);
}

#[no_mangle]
pub extern "win64" fn k32_get_last_error() -> u32 {
    LAST_ERROR.load(Ordering::SeqCst)
}

#[no_mangle]
pub extern "win64" fn k32_get_std_handle(which: i32) -> u64 {
    if which == STD_OUTPUT_HANDLE {
        STD_OUTPUT_TOKEN
    } else {
        u64::MAX
    }
}

#[no_mangle]
pub extern "win64" fn k32_write_file(
    handle: u64,
    buf: *const u8,
    num_bytes: u32,
    written: *mut u32,
    _overlapped: *mut u8,
) -> i32 {
    if handle == STD_OUTPUT_TOKEN && !buf.is_null() {
        let slice = unsafe { core::slice::from_raw_parts(buf, num_bytes as usize) };
        for &b in slice {
            serial_putc(b);
        }
        if !written.is_null() {
            unsafe { *written = num_bytes };
        }
        1
    } else {
        if !written.is_null() {
            unsafe { *written = 0 };
        }
        0
    }
}

#[no_mangle]
pub extern "win64" fn k32_exit_process(code: u32) -> ! {
    let base = EXIT_BASE.load(Ordering::SeqCst);
    if code == 42 {
        qemu_exit(base)
    } else {
        qemu_exit(base.wrapping_add(0x10))
    }
}

fn uefi_alloc_loader_code(system_table: *const u8, pages: usize) -> *mut u8 {
    if system_table.is_null() {
        return core::ptr::null_mut();
    }
    let boot_services = unsafe { *((system_table.add(0x60)) as *const *const u8) };
    if boot_services.is_null() {
        return core::ptr::null_mut();
    }
    type AllocatePagesFn =
        unsafe extern "efiapi" fn(alloc_type: usize, mem_type: usize, pages: usize, memory: *mut u64) -> usize;
    let alloc_pages: AllocatePagesFn =
        unsafe { *((boot_services.add(0x28)) as *const AllocatePagesFn) };
    let mut addr: u64 = 0;
    let status = unsafe { alloc_pages(0, 1, pages, &mut addr) };
    if status != 0 || addr == 0 {
        return core::ptr::null_mut();
    }
    addr as *mut u8
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    if end > data.len() {
        return None;
    }
    Some(u16::from_le_bytes([data[off], data[off + 1]]))
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    if end > data.len() {
        return None;
    }
    Some(u32::from_le_bytes([
        data[off],
        data[off + 1],
        data[off + 2],
        data[off + 3],
    ]))
}

fn read_u64(data: &[u8], off: usize) -> Option<u64> {
    let end = off.checked_add(8)?;
    if end > data.len() {
        return None;
    }
    Some(u64::from_le_bytes([
        data[off],
        data[off + 1],
        data[off + 2],
        data[off + 3],
        data[off + 4],
        data[off + 5],
        data[off + 6],
        data[off + 7],
    ]))
}

fn read_ascii(data: &[u8], off: usize) -> Option<&[u8]> {
    let mut end = off;
    for _ in 0..128 {
        if end >= data.len() {
            return None;
        }
        if data[end] == 0 {
            return Some(&data[off..end]);
        }
        end = end.checked_add(1)?;
    }
    None
}

fn ascii_eq_ignore_case(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for i in 0..a.len() {
        let ca = if a[i].is_ascii_uppercase() { a[i] + 32 } else { a[i] };
        let cb = if b[i].is_ascii_uppercase() { b[i] + 32 } else { b[i] };
        if ca != cb {
            return false;
        }
    }
    true
}

fn apply_relocations(image: &mut [u8], opt_bytes: &[u8], image_base: u64, load_addr: u64) {
    let num_dirs = match read_u32(opt_bytes, 108) {
        Some(v) => v,
        None => return,
    };
    if num_dirs < 6 {
        return;
    }
    let dd_off = 112usize + 5 * 8;
    let reloc_rva = match read_u32(opt_bytes, dd_off) {
        Some(v) => v as usize,
        None => return,
    };
    let reloc_size = match read_u32(opt_bytes, dd_off + 4) {
        Some(v) => v as usize,
        None => return,
    };
    if reloc_rva == 0 || reloc_size == 0 {
        return;
    }
    let reloc_end = match reloc_rva.checked_add(reloc_size) {
        Some(v) if v <= image.len() => v,
        _ => return,
    };
    let delta = load_addr.wrapping_sub(image_base);
    if delta == 0 {
        return;
    }
    let mut pos = reloc_rva;
    while pos < reloc_end {
        let page_rva = match read_u32(image, pos) {
            Some(v) => v as usize,
            None => break,
        };
        let block_size = match pos.checked_add(4).and_then(|o| read_u32(image, o)) {
            Some(v) => v as usize,
            None => break,
        };
        if block_size < 8 {
            break;
        }
        let block_end = match pos.checked_add(block_size) {
            Some(v) if v <= reloc_end && v <= image.len() => v,
            _ => break,
        };
        let entry_count = (block_size - 8) / 2;
        let mut entry_off = pos + 8;
        for _ in 0..entry_count {
            let entry = match read_u16(image, entry_off) {
                Some(v) => v,
                None => break,
            };
            entry_off += 2;
            if (entry >> 12) == 10 {
                let offset = (entry & 0x0FFF) as usize;
                if let Some(target) = page_rva.checked_add(offset) {
                    if let Some(val) = read_u64(image, target) {
                        let patched = val.wrapping_add(delta).to_le_bytes();
                        image[target..target + 8].copy_from_slice(&patched);
                    }
                }
            }
        }
        pos = block_end;
    }
}

fn resolve_kernel32(dll: &[u8], func: &[u8]) -> Option<u64> {
    if !ascii_eq_ignore_case(dll, b"kernel32.dll") {
        return None;
    }
    if func == b"SetLastError" {
        Some(k32_set_last_error as *const () as u64)
    } else if func == b"GetLastError" {
        Some(k32_get_last_error as *const () as u64)
    } else if func == b"GetStdHandle" {
        Some(k32_get_std_handle as *const () as u64)
    } else if func == b"WriteFile" {
        Some(k32_write_file as *const () as u64)
    } else if func == b"ExitProcess" {
        Some(k32_exit_process as *const () as u64)
    } else {
        None
    }
}

fn resolve_imports(image: &mut [u8], opt_bytes: &[u8]) -> bool {
    let num_dirs = match read_u32(opt_bytes, 108) {
        Some(v) => v,
        None => return false,
    };
    if num_dirs < 2 {
        return true;
    }
    let imp_rva = match read_u32(opt_bytes, 120) {
        Some(v) => v as usize,
        None => return false,
    };
    let imp_size = match read_u32(opt_bytes, 124) {
        Some(v) => v as usize,
        None => return false,
    };
    if imp_rva == 0 || imp_size == 0 {
        return true;
    }
    for idx in 0..64usize {
        let desc_off = match idx.checked_mul(20).and_then(|d| imp_rva.checked_add(d)) {
            Some(v) => v,
            None => return false,
        };
        let orig_first_thunk = match read_u32(image, desc_off) {
            Some(v) => v as usize,
            None => return false,
        };
        let name_rva = match desc_off.checked_add(12).and_then(|o| read_u32(image, o)) {
            Some(v) => v as usize,
            None => return false,
        };
        let first_thunk = match desc_off.checked_add(16).and_then(|o| read_u32(image, o)) {
            Some(v) => v as usize,
            None => return false,
        };
        if orig_first_thunk == 0 && name_rva == 0 && first_thunk == 0 {
            break;
        }
        let mut dll_buf = [0u8; 128];
        let dll_len = {
            let dll_name = match read_ascii(image, name_rva) {
                Some(v) => v,
                None => return false,
            };
            dll_buf[..dll_name.len()].copy_from_slice(dll_name);
            dll_name.len()
        };
        let thunk_rva = if orig_first_thunk != 0 {
            orig_first_thunk
        } else {
            first_thunk
        };
        for i in 0..256usize {
            let entry_off = match i.checked_mul(8).and_then(|d| thunk_rva.checked_add(d)) {
                Some(v) => v,
                None => return false,
            };
            let entry = match read_u64(image, entry_off) {
                Some(v) => v,
                None => return false,
            };
            if entry == 0 {
                break;
            }
            if entry & (1u64 << 63) != 0 {
                return false;
            }
            let func_off = match ((entry & 0xFFFF_FFFF) as usize).checked_add(2) {
                Some(v) => v,
                None => return false,
            };
            let addr = {
                let func_name = match read_ascii(image, func_off) {
                    Some(v) => v,
                    None => return false,
                };
                match resolve_kernel32(&dll_buf[..dll_len], func_name) {
                    Some(v) => v,
                    None => return false,
                }
            };
            let patch_off = match i.checked_mul(8).and_then(|d| first_thunk.checked_add(d)) {
                Some(v) => v,
                None => return false,
            };
            let patch_end = match patch_off.checked_add(8) {
                Some(v) if v <= image.len() => v,
                _ => return false,
            };
            image[patch_off..patch_end].copy_from_slice(&addr.to_le_bytes());
        }
    }
    true
}

fn dispatch_tls_callbacks(image: &[u8], opt_bytes: &[u8], load_addr: u64) {
    let num_dirs = match read_u32(opt_bytes, 108) {
        Some(v) => v,
        None => return,
    };
    if num_dirs < 10 {
        return;
    }
    let dd_off = 112usize + 9 * 8;
    let tls_rva = match read_u32(opt_bytes, dd_off) {
        Some(v) => v as usize,
        None => return,
    };
    let tls_size = match read_u32(opt_bytes, dd_off + 4) {
        Some(v) => v,
        None => return,
    };
    if tls_rva == 0 || tls_size == 0 {
        return;
    }
    if tls_rva.checked_add(40).map_or(true, |end| end > image.len()) {
        return;
    }
    let callbacks_va = match tls_rva.checked_add(24).and_then(|o| read_u64(image, o)) {
        Some(v) if v >= load_addr => v,
        _ => return,
    };
    let cb_rva = (callbacks_va - load_addr) as usize;
    if cb_rva >= image.len() {
        return;
    }
    type TlsCb = unsafe extern "win64" fn(u64, u32, u64);
    for i in 0..64usize {
        let off = match i.checked_mul(8).and_then(|d| cb_rva.checked_add(d)) {
            Some(v) => v,
            None => break,
        };
        let cb_addr = match read_u64(image, off) {
            Some(v) if v != 0 => v,
            _ => break,
        };
        let cb: TlsCb = unsafe { core::mem::transmute(cb_addr) };
        unsafe { cb(load_addr, 1, 0) };
    }
}

fn draw_light_theme_gop_frame(system_table: *const u8) -> bool {
    if system_table.is_null() {
        return false;
    }
    let boot_services = unsafe { *(system_table.add(0x60) as *const *const u8) };
    if boot_services.is_null() {
        return false;
    }
    type LocateProtocolFn =
        unsafe extern "efiapi" fn(guid: *const u8, registration: *mut u8, iface: *mut *mut u8) -> usize;
    let locate_protocol: LocateProtocolFn =
        unsafe { *(boot_services.add(0x140) as *const LocateProtocolFn) };

    let guid: [u8; 16] = [
        0xde, 0xa9, 0x42, 0x90, 0xdc, 0x23, 0x38, 0x4a, 0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51,
        0x6a,
    ];
    let mut gop: *mut u8 = core::ptr::null_mut();
    let status = unsafe { locate_protocol(guid.as_ptr(), core::ptr::null_mut(), &mut gop) };
    if status != 0 || gop.is_null() {
        return false;
    }
    let mode = unsafe { *(gop.add(0x18) as *const *const u8) };
    if mode.is_null() {
        return false;
    }
    let info = unsafe { *(mode.add(0x08) as *const *const u8) };
    if info.is_null() {
        return false;
    }
    let width = unsafe { *(info.add(0x04) as *const u32) };
    let height = unsafe { *(info.add(0x08) as *const u32) };
    let pixel_format = unsafe { *(info.add(0x0C) as *const u32) };
    let stride = unsafe { *(info.add(0x20) as *const u32) };
    let fb_base = unsafe { *(mode.add(0x18) as *const u64) };
    let fb_size = unsafe { *(mode.add(0x20) as *const usize) };

    if width == 0 || height == 0 || stride == 0 || fb_base == 0 {
        return false;
    }
    if pixel_format != 0 && pixel_format != 1 {
        return false;
    }
    let total = match (stride as usize)
        .checked_mul(height as usize)
        .and_then(|v| v.checked_mul(4))
    {
        Some(v) if v <= fb_size => v,
        _ => return false,
    };
    let _ = total;

    let win_x = width / 6;
    let win_y = height / 6;
    let win_w = width * 2 / 3;
    let win_h = height * 2 / 3;
    let win_x_end = win_x + win_w;
    let win_y_end = win_y + win_h;
    let taskbar_y = height.saturating_sub(36);

    let fb = fb_base as *mut u32;
    for y in 0..height {
        for x in 0..width {
            let (r, g, b): (u8, u8, u8) = if y >= taskbar_y {
                if y == taskbar_y {
                    (0xCC, 0xCC, 0xCC)
                } else {
                    (0xF3, 0xF3, 0xF3)
                }
            } else if x >= win_x && x < win_x_end && y >= win_y && y < win_y_end {
                if x == win_x || x == win_x_end - 1 || y == win_y || y == win_y_end - 1 {
                    (0x00, 0x78, 0xD7)
                } else if y >= win_y + 30 && y < win_y + 32 {
                    (0x00, 0x78, 0xD7)
                } else {
                    (0xFF, 0xFF, 0xFF)
                }
            } else {
                (0xE8, 0xEE, 0xF5)
            };
            // UEFI PixelFormat 0 = RGBX8888 (mem [R,G,B,0]), 1 = BGRX8888 (mem [B,G,R,0] == XRGB8888)
            let pixel: u32 = if pixel_format == 0 {
                ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
            } else {
                ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
            };
            let idx = (y as usize) * (stride as usize) + (x as usize);
            unsafe {
                core::ptr::write_volatile(fb.add(idx), pixel);
            }
        }
    }
    true
}

#[no_mangle]
pub extern "efiapi" fn efi_main(_image_handle: *mut c_void, system_table: *mut c_void) -> usize {
    serial_print("UEFI RustNT WinTest start\n");
    let mode_str = option_env!("UEFI_RUNNER_MODE").unwrap_or("win_con");
    if mode_str == "gop_gui" {
        if draw_light_theme_gop_frame(system_table as *const u8) {
            serial_print("GOP LIGHT THEME FRAME PASS\n");
            qemu_exit(0x18);
        } else {
            serial_print("GOP LIGHT THEME FRAME FAIL\n");
            qemu_exit(0x3C);
        }
    }
    let (pe, exit_base) = match mode_str {
        "reloc" => (PE_RELOC, 0x15u8),
        "tls_cb" => (PE_TLS, 0x14u8),
        "iat" => (PE_IAT, 0x16u8),
        _ => (PE_WIN_CON, 0x17u8),
    };
    EXIT_BASE.store(exit_base, Ordering::SeqCst);

    let nt_off = match read_u32(pe, 0x3C) {
        Some(v) if (v as usize) + 4 <= pe.len() && &pe[v as usize..v as usize + 4] == b"PE\0\0" => {
            v as usize
        }
        _ => {
            serial_print("BAD PE HEADER\n");
            qemu_exit(0x3E);
        }
    };
    let fh = nt_off + 4;
    let num_sections = read_u16(pe, fh + 2).unwrap_or(0) as usize;
    let opt_size = read_u16(pe, fh + 16).unwrap_or(0) as usize;
    let opt = fh + 20;
    if read_u16(pe, opt).unwrap_or(0) != 0x20B {
        serial_print("NOT PE32+\n");
        qemu_exit(0x3E);
    }
    let entry_rva = read_u32(pe, opt + 16).unwrap_or(0) as usize;
    let image_base = read_u64(pe, opt + 24).unwrap_or(0);
    let size_of_headers = read_u32(pe, opt + 60).unwrap_or(0) as usize;

    let alloc_ptr = uefi_alloc_loader_code(system_table as *const u8, IMAGE_PAGES);
    if alloc_ptr.is_null() {
        serial_print("ALLOCATE PAGES FAILED\n");
        qemu_exit(0x3D);
    }
    let image = unsafe { core::slice::from_raw_parts_mut(alloc_ptr, IMAGE_CAP) };
    for b in image.iter_mut() {
        *b = 0;
    }

    let hdr_len = size_of_headers.min(pe.len()).min(image.len());
    image[..hdr_len].copy_from_slice(&pe[..hdr_len]);

    let sec_off = opt + opt_size;
    for i in 0..num_sections {
        let s = match i.checked_mul(40).and_then(|d| sec_off.checked_add(d)) {
            Some(v) => v,
            None => break,
        };
        let va = read_u32(pe, s + 12).unwrap_or(0) as usize;
        let raw_size = read_u32(pe, s + 16).unwrap_or(0) as usize;
        let raw_ptr = read_u32(pe, s + 20).unwrap_or(0) as usize;
        if va < image.len() && raw_ptr < pe.len() {
            let copy_len = raw_size.min(pe.len() - raw_ptr).min(image.len() - va);
            image[va..va + copy_len].copy_from_slice(&pe[raw_ptr..raw_ptr + copy_len]);
        }
    }

    let load_addr = image.as_ptr() as u64;
    apply_relocations(image, &pe[opt..], image_base, load_addr);
    if !resolve_imports(image, &pe[opt..]) {
        serial_print("UNRESOLVED IMPORT\n");
        qemu_exit(0x3F);
    }
    dispatch_tls_callbacks(image, &pe[opt..], load_addr);

    type PeEntry = unsafe extern "win64" fn() -> u64;
    let entry: PeEntry = unsafe { core::mem::transmute(load_addr.wrapping_add(entry_rva as u64)) };
    serial_print("UEFI jumping to PE32+ entry\n");
    let ret = unsafe { entry() };
    if ret == 42 {
        qemu_exit(exit_base)
    } else {
        qemu_exit(exit_base.wrapping_add(0x10))
    }
}
