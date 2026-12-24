#![no_std]
extern crate alloc;

use alloc::vec::Vec;

use rustnt_abi::{
    NtStatus, STATUS_ACCESS_DENIED, STATUS_INVALID_IMAGE_FORMAT, STATUS_INVALID_PARAMETER,
};
use rustnt_mm::{AddressSpace, BackingKind};
use rustnt_pal::{Pal, VmProtection};

pub mod pe_exec;
pub use pe_exec::*;

pub const IMAGE_DOS_SIGNATURE: u16 = 0x5A4D;
pub const IMAGE_NT_SIGNATURE: u32 = 0x0000_4550;
pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
pub const IMAGE_NT_OPTIONAL_HDR64_MAGIC: u16 = 0x020B;
pub const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
pub const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
pub const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeSection {
    pub name: [u8; 8],
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub size_of_raw_data: u32,
    pub pointer_to_raw_data: u32,
    pub characteristics: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeImage {
    pub image_base: u64,
    pub entry_point_rva: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub sections: Vec<PeSection>,
    pub has_reloc_dir: bool,
    pub has_tls_dir: bool,
    pub has_import_dir: bool,
}

fn read_u16(bytes: &[u8], off: usize) -> Result<u16, NtStatus> {
    let end = off.checked_add(2).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if end > bytes.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    Ok(u16::from_le_bytes([bytes[off], bytes[off + 1]]))
}

fn read_u32(bytes: &[u8], off: usize) -> Result<u32, NtStatus> {
    let end = off.checked_add(4).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if end > bytes.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    Ok(u32::from_le_bytes([
        bytes[off],
        bytes[off + 1],
        bytes[off + 2],
        bytes[off + 3],
    ]))
}

fn read_u64(bytes: &[u8], off: usize) -> Result<u64, NtStatus> {
    let end = off.checked_add(8).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if end > bytes.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    Ok(u64::from_le_bytes([
        bytes[off],
        bytes[off + 1],
        bytes[off + 2],
        bytes[off + 3],
        bytes[off + 4],
        bytes[off + 5],
        bytes[off + 6],
        bytes[off + 7],
    ]))
}

pub fn parse_pe32_plus(bytes: &[u8]) -> Result<PeImage, NtStatus> {
    if bytes.len() < 64 {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    if read_u16(bytes, 0)? != IMAGE_DOS_SIGNATURE {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let e_lfanew = read_u32(bytes, 0x3C)? as usize;
    if e_lfanew.checked_add(4).is_none_or(|e| e > bytes.len()) || e_lfanew < 64 {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    if read_u32(bytes, e_lfanew)? != IMAGE_NT_SIGNATURE {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let file_header_off = e_lfanew.checked_add(4).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if file_header_off
        .checked_add(20)
        .is_none_or(|e| e > bytes.len())
    {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    if read_u16(bytes, file_header_off)? != IMAGE_FILE_MACHINE_AMD64 {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let num_sections = read_u16(bytes, file_header_off + 2)? as usize;
    let size_opt = read_u16(bytes, file_header_off + 16)? as usize;
    let opt_off = file_header_off
        .checked_add(20)
        .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if opt_off
        .checked_add(size_opt)
        .is_none_or(|e| e > bytes.len())
        || size_opt < 112
    {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    if read_u16(bytes, opt_off)? != IMAGE_NT_OPTIONAL_HDR64_MAGIC {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let entry_point_rva = read_u32(bytes, opt_off + 16)?;
    let image_base = read_u64(bytes, opt_off + 24)?;
    let size_of_image = read_u32(bytes, opt_off + 56)?;
    let size_of_headers = read_u32(bytes, opt_off + 60)?;
    let num_dirs = read_u32(bytes, opt_off + 108)? as usize;
    let mut has_import_dir = false;
    let mut has_reloc_dir = false;
    let mut has_tls_dir = false;
    if num_dirs > 0 && size_opt >= 112 + 16 {
        let dir_off = opt_off
            .checked_add(112)
            .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        let check = |idx: usize| -> Result<bool, NtStatus> {
            if idx >= num_dirs {
                return Ok(false);
            }
            let o = dir_off
                .checked_add(idx * 16)
                .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
            if o.checked_add(8).is_none_or(|e| e > bytes.len()) {
                return Ok(false);
            }
            Ok(read_u32(bytes, o)? != 0)
        };
        has_import_dir = check(1)?;
        has_reloc_dir = check(5)?;
        has_tls_dir = check(9)?;
    }
    let section_off = opt_off
        .checked_add(size_opt)
        .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if section_off
        .checked_add(num_sections * 40)
        .is_none_or(|e| e > bytes.len())
    {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let mut sections = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let o = section_off + i * 40;
        let mut name = [0u8; 8];
        name.copy_from_slice(&bytes[o..o + 8]);
        let virtual_size = read_u32(bytes, o + 8)?;
        let virtual_address = read_u32(bytes, o + 12)?;
        let size_of_raw_data = read_u32(bytes, o + 16)?;
        let pointer_to_raw_data = read_u32(bytes, o + 20)?;
        let characteristics = read_u32(bytes, o + 36)?;
        if size_of_raw_data != 0 {
            let end = (pointer_to_raw_data as u64)
                .checked_add(size_of_raw_data as u64)
                .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
            if end > bytes.len() as u64 {
                return Err(STATUS_INVALID_IMAGE_FORMAT);
            }
        }
        sections.push(PeSection {
            name,
            virtual_size,
            virtual_address,
            size_of_raw_data,
            pointer_to_raw_data,
            characteristics,
        });
    }
    Ok(PeImage {
        image_base,
        entry_point_rva,
        size_of_image,
        size_of_headers,
        sections,
        has_reloc_dir,
        has_tls_dir,
        has_import_dir,
    })
}

pub fn section_protection(characteristics: u32, allow_wx: bool) -> Result<VmProtection, NtStatus> {
    let write = characteristics & IMAGE_SCN_MEM_WRITE != 0;
    let exec = characteristics & IMAGE_SCN_MEM_EXECUTE != 0;
    let read = characteristics & IMAGE_SCN_MEM_READ != 0;
    if write && exec && !allow_wx {
        return Err(STATUS_ACCESS_DENIED);
    }
    Ok(match (read, write, exec) {
        (_, true, true) => VmProtection::ExecuteReadWrite,
        (_, false, true) => VmProtection::ExecuteRead,
        (true, true, false) => VmProtection::ReadWrite,
        (true, false, false) => VmProtection::ReadOnly,
        _ => VmProtection::None,
    })
}

fn align_up_page(value: u64) -> u64 {
    (value + 0xFFF) & !0xFFF
}

#[allow(clippy::too_many_arguments)]
pub fn map_pe_image(
    pal: &mut dyn Pal,
    addr_space: &mut AddressSpace,
    image: &PeImage,
    image_bytes: &[u8],
    preferred_base: u64,
    data_id: u64,
    authority_epoch: u64,
    allow_wx: bool,
) -> Result<(u64, u64), NtStatus> {
    let base = preferred_base & !0xFFFu64;
    let size = align_up_page(image.size_of_image as u64);
    if size == 0 {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let mapped_base = addr_space.reserve(pal, base, size, authority_epoch)?;
    let result = (|| -> Result<(), NtStatus> {
        let header_len = if image.size_of_headers != 0 {
            align_up_page(image.size_of_headers as u64)
        } else {
            0
        };
        if header_len != 0 {
            addr_space.commit(
                pal,
                mapped_base,
                header_len,
                VmProtection::ReadOnly,
                BackingKind::Image { data_id, offset: 0 },
                authority_epoch,
            )?;
            let header_bytes = &image_bytes[..(header_len as usize).min(image_bytes.len())];
            addr_space.load_image_bytes(mapped_base, header_bytes)?;
        }
        for section in &image.sections {
            let protection = section_protection(section.characteristics, allow_wx)?;
            let raw_len = if section.virtual_size != 0 {
                section.virtual_size as u64
            } else {
                section.size_of_raw_data as u64
            };
            if raw_len == 0 {
                continue;
            }
            let commit_size = align_up_page(raw_len);
            let va = mapped_base
                .checked_add(section.virtual_address as u64)
                .ok_or(STATUS_INVALID_PARAMETER)?;
            // Skip sections overlapping the header page range.
            if header_len != 0 && va < mapped_base + header_len {
                continue;
            }
            addr_space.commit(
                pal,
                va,
                commit_size,
                protection,
                BackingKind::Image {
                    data_id,
                    offset: section.pointer_to_raw_data as u64,
                },
                authority_epoch,
            )?;
            let raw_start = section.pointer_to_raw_data as usize;
            let raw_len = section.size_of_raw_data as usize;
            if raw_len > 0 && raw_start < image_bytes.len() {
                let raw_end = (raw_start + raw_len).min(image_bytes.len());
                addr_space.load_image_bytes(va, &image_bytes[raw_start..raw_end])?;
            }
        }
        Ok(())
    })();
    if let Err(status) = result {
        let _ = addr_space.release(pal, mapped_base);
        return Err(status);
    }
    let entry = mapped_base
        .checked_add(image.entry_point_rva as u64)
        .ok_or(STATUS_INVALID_PARAMETER)?;
    Ok((mapped_base, entry))
}

pub fn build_minimal_pe32_plus_for_test(
    image_base: u64,
    entry_rva: u32,
    section_chars: u32,
) -> Vec<u8> {
    let size_of_headers: u32 = 0x200;
    let section_raw: u32 = 0x200;
    let mut bytes = alloc::vec![0u8; 0x300];
    bytes[0] = b'M';
    bytes[1] = b'Z';
    bytes[0x3C..0x40].copy_from_slice(&64u32.to_le_bytes());
    bytes[64..68].copy_from_slice(&IMAGE_NT_SIGNATURE.to_le_bytes());
    let fh = 68usize;
    bytes[fh..fh + 2].copy_from_slice(&IMAGE_FILE_MACHINE_AMD64.to_le_bytes());
    bytes[fh + 2..fh + 4].copy_from_slice(&1u16.to_le_bytes());
    bytes[fh + 16..fh + 18].copy_from_slice(&240u16.to_le_bytes());
    let opt = fh + 20;
    bytes[opt..opt + 2].copy_from_slice(&IMAGE_NT_OPTIONAL_HDR64_MAGIC.to_le_bytes());
    bytes[opt + 16..opt + 20].copy_from_slice(&entry_rva.to_le_bytes());
    bytes[opt + 24..opt + 32].copy_from_slice(&image_base.to_le_bytes());
    bytes[opt + 56..opt + 60].copy_from_slice(&0x2000u32.to_le_bytes());
    bytes[opt + 60..opt + 64].copy_from_slice(&size_of_headers.to_le_bytes());
    bytes[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());
    let sec = opt + 240;
    bytes[sec..sec + 8].copy_from_slice(b".text\0\0\0");
    bytes[sec + 8..sec + 12].copy_from_slice(&0x100u32.to_le_bytes());
    bytes[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
    bytes[sec + 16..sec + 20].copy_from_slice(&0x100u32.to_le_bytes());
    bytes[sec + 20..sec + 24].copy_from_slice(&section_raw.to_le_bytes());
    bytes[sec + 36..sec + 40].copy_from_slice(&section_chars.to_le_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use rustnt_pal::MockPal;
    use rustnt_pal::ResourceRef;

    fn make_addr_space(pal: &mut MockPal, pages: u64) -> AddressSpace {
        let domain: ResourceRef = pal.domain_create(pages).unwrap();
        AddressSpace::new(domain)
    }

    #[test]
    fn valid_pe_parse_and_map() {
        let bytes = build_minimal_pe32_plus_for_test(
            0x140000000,
            0x1000,
            IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_MEM_READ,
        );
        let image = parse_pe32_plus(&bytes).unwrap();
        assert_eq!(image.image_base, 0x140000000);
        assert_eq!(image.entry_point_rva, 0x1000);
        assert_eq!(image.sections.len(), 1);
        let mut pal = MockPal::new();
        let mut aspace = make_addr_space(&mut pal, 2);
        let (base, entry) = map_pe_image(
            &mut pal,
            &mut aspace,
            &image,
            &bytes,
            0x140000000,
            42,
            1,
            false,
        )
        .unwrap();
        assert_eq!(base, 0x140000000);
        assert_eq!(entry, 0x140001000);
    }

    #[test]
    fn truncated_returns_invalid_without_panic() {
        let bytes = build_minimal_pe32_plus_for_test(0x140000000, 0x1000, IMAGE_SCN_MEM_READ);
        let truncated: Vec<u8> = bytes[..100].to_vec();
        assert_eq!(
            parse_pe32_plus(&truncated).unwrap_err(),
            STATUS_INVALID_IMAGE_FORMAT
        );
        assert_eq!(
            parse_pe32_plus(&[]).unwrap_err(),
            STATUS_INVALID_IMAGE_FORMAT
        );
        assert_eq!(
            parse_pe32_plus(&[0u8; 10]).unwrap_err(),
            STATUS_INVALID_IMAGE_FORMAT
        );
    }

    #[test]
    fn wx_denied_when_not_allowed() {
        let chars = IMAGE_SCN_MEM_WRITE | IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_MEM_READ;
        assert_eq!(
            section_protection(chars, false).unwrap_err(),
            STATUS_ACCESS_DENIED
        );
        assert_eq!(
            section_protection(chars, true).unwrap(),
            VmProtection::ExecuteReadWrite
        );
    }

    #[test]
    fn wx_map_rolls_back_reservation() {
        let chars = IMAGE_SCN_MEM_WRITE | IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_MEM_READ;
        let bytes = build_minimal_pe32_plus_for_test(0x140000000, 0x1000, chars);
        let image = parse_pe32_plus(&bytes).unwrap();
        let mut pal = MockPal::new();
        let mut aspace = make_addr_space(&mut pal, 2);
        let result = map_pe_image(
            &mut pal,
            &mut aspace,
            &image,
            &bytes,
            0x140000000,
            42,
            1,
            false,
        );
        assert_eq!(result.unwrap_err(), STATUS_ACCESS_DENIED);
        assert_eq!(aspace.vad_count(), 0);
    }
}
