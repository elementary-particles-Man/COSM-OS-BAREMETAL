#![no_std]
#![no_main]

extern crate core;

use core::panic::PanicInfo;

static PE_HELLO: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/hello.exe");
static PE_RELOC: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/reloc_test.exe");
static PE_TLS: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/tls_test.exe");
static PE_IAT: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/iat_test.exe");
static PE_WIN_CON: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/hello_win.exe");

static mut K32_LAST_ERROR: u32 = 0;
static mut K32_EXIT_MODE: u64 = 6;

const STD_OUTPUT_HANDLE: i32 = -11;
const STD_OUTPUT_TOKEN: u64 = 0x1001;

extern "win64" fn k32_set_last_error(err: u32) {
    unsafe { K32_LAST_ERROR = err };
}

extern "win64" fn k32_get_last_error() -> u32 {
    unsafe { K32_LAST_ERROR }
}

extern "win64" fn k32_get_std_handle(n_std_handle: i32) -> u64 {
    if n_std_handle == STD_OUTPUT_HANDLE {
        STD_OUTPUT_TOKEN
    } else {
        u64::MAX
    }
}

extern "win64" fn k32_write_file(
    handle: u64,
    buf: *const u8,
    n_bytes: u32,
    written: *mut u32,
    _overlapped: *mut u8,
) -> i32 {
    if handle != STD_OUTPUT_TOKEN || buf.is_null() {
        return 0;
    }
    let slice = unsafe { core::slice::from_raw_parts(buf, n_bytes as usize) };
    for &b in slice {
        serial_write(b);
    }
    if !written.is_null() {
        unsafe { *written = n_bytes };
    }
    1
}

extern "win64" fn k32_exit_process(code: u32) -> ! {
    let mode = unsafe { K32_EXIT_MODE };
    unsafe { verify_eax42(code as u64, mode) }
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

fn read_ascii(image: &[u8], off: usize) -> Option<&[u8]> {
    let mut end = off;
    for _ in 0..128 {
        if end >= image.len() {
            return None;
        }
        if image[end] == 0 {
            return Some(&image[off..end]);
        }
        end = end.checked_add(1)?;
    }
    None
}

fn resolve_kernel32_stub(dll: &[u8], func: &[u8]) -> Option<u64> {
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

fn resolve_imports(
    image: &mut [u8],
    opt_bytes: &[u8],
    resolve: fn(dll: &[u8], func: &[u8]) -> Option<u64>,
) -> bool {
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
            let hint_name_rva = (entry & 0xFFFF_FFFF) as usize;
            let func_off = match hint_name_rva.checked_add(2) {
                Some(v) => v,
                None => return false,
            };
            let addr = {
                let func_name = match read_ascii(image, func_off) {
                    Some(v) => v,
                    None => return false,
                };
                match resolve(&dll_buf[..dll_len], func_name) {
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

extern "C" {
    fn serial_putc(b: u8);
    fn call_pe(entry: u64, stack: u64, mode: u64) -> u64;
    fn call_tls_cb(cb: u64, dll_handle: u64, reason: u64, stack: u64);
    fn verify_eax42(value: u64, mode: u64) -> !;
    fn asm_ret42() -> u64;
}

#[no_mangle]
pub extern "C" fn test_ret42() -> u64 {
    42
}


fn serial_write(b: u8) {
    unsafe { serial_putc(b) }
}

fn serial_print(s: &str) {
    for b in s.bytes() {
        serial_write(b);
    }
}

extern "C" {
    fn asm_copy(dst: *mut u8, src: *const u8, n: usize);
}

#[inline(never)]
fn copy_bytes(dst: *mut u8, src: *const u8, n: usize) {
    unsafe { asm_copy(dst, src, n) }
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    if end > data.len() {
        return None;
    }
    Some(u32::from_le_bytes(data[off..off + 4].try_into().unwrap()))
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    if end > data.len() {
        return None;
    }
    Some(u16::from_le_bytes(data[off..off + 2].try_into().unwrap()))
}

fn read_u64(data: &[u8], off: usize) -> Option<u64> {
    let end = off.checked_add(8)?;
    if end > data.len() {
        return None;
    }
    Some(u64::from_le_bytes(data[off..off + 8].try_into().unwrap()))
}

fn apply_relocations(image: &mut [u8], opt_bytes: &[u8], image_base: u64, load_addr: u64) {
    let num_dirs = match read_u32(opt_bytes, 108) {
        Some(v) => v,
        None => return,
    };
    if num_dirs < 6 {
        return;
    }
    let dd_offset = 112usize + 5 * 8;
    let reloc_rva = match read_u32(opt_bytes, dd_offset) {
        Some(v) => v,
        None => return,
    };
    let reloc_size = match read_u32(opt_bytes, dd_offset + 4) {
        Some(v) => v,
        None => return,
    };
    if reloc_rva == 0 || reloc_size == 0 {
        return;
    }
    let reloc_end = match (reloc_rva as usize).checked_add(reloc_size as usize) {
        Some(v) if v <= image.len() => v,
        _ => return,
    };
    let delta = load_addr.wrapping_sub(image_base);
    if delta == 0 {
        return;
    }
    let mut pos = reloc_rva as usize;
    while pos < reloc_end {
        let page_rva = match read_u32(image, pos) {
            Some(v) => v,
            None => break,
        };
        let block_size = match pos.checked_add(4).and_then(|o| read_u32(image, o)) {
            Some(v) => v,
            None => break,
        };
        if block_size < 8 {
            break;
        }
        let block_end = match pos.checked_add(block_size as usize) {
            Some(v) if v <= reloc_end && v <= image.len() => v,
            _ => break,
        };
        let entry_count = (block_size as usize - 8) / 2;
        let mut entry_offset = pos + 8;
        for _ in 0..entry_count {
            let entry = match read_u16(image, entry_offset) {
                Some(v) => v,
                None => break,
            };
            entry_offset += 2;
            let rel_type = entry >> 12;
            let offset = (entry & 0x0FFF) as usize;
            if rel_type == 10 {
                if let Some(target) = (page_rva as usize).checked_add(offset) {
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

fn dispatch_tls_callbacks(
    image: &[u8],
    opt_bytes: &[u8],
    load_addr: u64,
    cb_trampoline: unsafe extern "C" fn(cb: u64, dll_handle: u64, reason: u64, stack: u64),
    stack: u64,
) {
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
    let callbacks_va = match tls_rva.checked_add(24).and_then(|off| read_u64(image, off)) {
        Some(v) if v >= load_addr => v,
        _ => return,
    };
    let cb_rva = (callbacks_va - load_addr) as usize;
    if cb_rva >= image.len() {
        return;
    }
    for i in 0..64usize {
        let off = match i.checked_mul(8).and_then(|d| cb_rva.checked_add(d)) {
            Some(v) => v,
            None => break,
        };
        let cb = match read_u64(image, off) {
            Some(v) if v != 0 => v,
            _ => break,
        };
        unsafe {
            cb_trampoline(cb, load_addr, 1, stack);
        }
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    serial_print("PANIC\n");
    loop {
        unsafe { core::arch::asm!("hlt") };
    }
}

#[no_mangle]
extern "C" fn main() -> ! {
    serial_print("main start\n");
    let mode_str: &str = option_env!("PE_RUNNER_MODE").unwrap_or("asm");
    if mode_str == "asm" {
        let v: u64 = test_ret42();
        unsafe { verify_eax42(v, 0) };
    }
    if mode_str == "rust_asm" {
        let v: u64 = test_ret42();
        unsafe { verify_eax42(v, 1) };
    }
    let pe = if mode_str == "reloc" {
        PE_RELOC
    } else if mode_str == "tls_cb" {
        PE_TLS
    } else if mode_str == "iat" {
        PE_IAT
    } else if mode_str == "win_con" {
        PE_WIN_CON
    } else {
        PE_HELLO
    };
    serial_print("pe len ok\n");
    // MZ header -> NT headers offset.
    let nt_off = match read_u32(pe, 0x3C) {
        Some(v) if (v as usize) + 4 <= pe.len() && &pe[(v as usize)..(v as usize) + 4] == b"PE\0\0" => v as usize,
        _ => {
            serial_print("BAD PE HEADER\n");
            loop { unsafe { core::arch::asm!("hlt") }; }
        }
    };
    let fh = nt_off + 4;
    let num_sections = read_u16(pe, fh + 2).unwrap_or(0) as usize;
    let opt_size = read_u16(pe, fh + 16).unwrap_or(0) as usize;
    let opt = fh + 20;
    let magic = read_u16(pe, opt).unwrap_or(0);
    if magic != 0x20B {
        serial_print("NOT PE32+\n");
        loop { unsafe { core::arch::asm!("hlt") }; }
    }
    let entry_rva = read_u32(pe, opt + 16).unwrap_or(0);
    let image_base = u64::from_le_bytes(pe[opt + 24..opt + 32].try_into().unwrap());
    let size_of_image = read_u32(pe, opt + 56).unwrap_or(0);
    let size_of_headers = read_u32(pe, opt + 60).unwrap_or(0);

    // Copy headers and sections into a zeroed image at image_base.
    #[used]
    #[link_section = ".text.pe_image"]
    static mut PE_IMAGE: [u8; 0x10000] = [0; 0x10000];
    let image: &mut [u8; 0x10000] = unsafe { &mut PE_IMAGE };
    serial_print("headers ok\n");
    let copy_len = (size_of_headers as usize).min(pe.len()).min(image.len());
    copy_bytes(image.as_mut_ptr(), pe.as_ptr(), copy_len);
    serial_print("headers copied\n");

    let sec_off = opt + opt_size;
    for i in 0..num_sections {
        let s = sec_off + i * 40;
        let virtual_size = read_u32(pe, s + 8).unwrap_or(0) as usize;
        let virtual_address = read_u32(pe, s + 12).unwrap_or(0) as usize;
        let size_of_raw_data = read_u32(pe, s + 16).unwrap_or(0) as usize;
        let pointer_to_raw_data = read_u32(pe, s + 20).unwrap_or(0) as usize;
        let dst = virtual_address.min(image.len());
        let src_end = (pointer_to_raw_data + size_of_raw_data).min(pe.len());
        let mut copied = 0usize;
        if dst < image.len() && pointer_to_raw_data < src_end {
            copied = (src_end - pointer_to_raw_data).min(image.len() - dst);
            unsafe {
                copy_bytes(
                    image.as_mut_ptr().add(dst),
                    pe.as_ptr().add(pointer_to_raw_data),
                    copied,
                );
            }
        }
        // Zero-fill only the tail of the virtual range beyond raw data.
        let v_end = (virtual_address + virtual_size.max(size_of_raw_data)).min(image.len());
        if dst + copied < v_end {
            for b in &mut image[dst + copied..v_end] {
                *b = 0;
            }
        }
    }

    // Place the loaded image at image_base (identity-mapped by the bootloader
    // via the multiboot page tables is NOT assumed; instead we copy into a
    // known physical area and jump there).
    let load_addr: u64 = image.as_ptr() as u64;
    apply_relocations(image, &pe[opt..], image_base, load_addr);
    if mode_str == "iat" || mode_str == "win_con" {
        unsafe { K32_EXIT_MODE = if mode_str == "win_con" { 7 } else { 6 } };
        if !resolve_imports(image, &pe[opt..], resolve_kernel32_stub) {
            serial_print("UNRESOLVED IMPORT\n");
            loop {
                unsafe { core::arch::asm!("hlt") };
            }
        }
    }
    dispatch_tls_callbacks(image, &pe[opt..], load_addr, call_tls_cb, 0x500000);

    serial_print("PE loaded, jumping to entry\n");
    let entry: u64 = load_addr + entry_rva as u64;
    let pe_mode: u64 = if mode_str == "loader" {
        3
    } else if mode_str == "tls_cb" {
        4
    } else if mode_str == "reloc" {
        5
    } else if mode_str == "iat" {
        6
    } else if mode_str == "win_con" {
        7
    } else {
        2
    };
    let _result: u64 = unsafe { call_pe(entry, 0x500000, pe_mode) };
    serial_print("PE fallback returned\n");
    loop {
        unsafe { core::arch::asm!("hlt") };
    }
}
