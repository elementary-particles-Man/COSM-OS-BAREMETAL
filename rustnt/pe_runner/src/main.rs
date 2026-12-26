#![no_std]
#![no_main]

extern crate core;

use core::panic::PanicInfo;

static PE_HELLO: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/hello.exe");
static PE_RELOC: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/reloc_test.exe");
static PE_TLS: &[u8] = include_bytes!("../../crates/loader/tests/fixtures/tls_test.exe");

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
    dispatch_tls_callbacks(image, &pe[opt..], load_addr, call_tls_cb, 0x500000);

    serial_print("PE loaded, jumping to entry\n");
    let entry: u64 = load_addr + entry_rva as u64;
    let pe_mode: u64 = if mode_str == "loader" {
        3
    } else if mode_str == "tls_cb" {
        4
    } else if mode_str == "reloc" {
        5
    } else {
        2
    };
    let _result: u64 = unsafe { call_pe(entry, 0x500000, pe_mode) };
    serial_print("PE fallback returned\n");
    loop {
        unsafe { core::arch::asm!("hlt") };
    }
}
