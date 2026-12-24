use alloc::string::{String, ToString};
use alloc::vec::Vec;
use rustnt_abi::{NtStatus, STATUS_INVALID_IMAGE_FORMAT, STATUS_OBJECT_NAME_NOT_FOUND};

pub const IMAGE_REL_BASED_ABSOLUTE: u16 = 0;
pub const IMAGE_REL_BASED_DIR64: u16 = 10;
pub const IMAGE_ORDINAL_FLAG64: u64 = 0x8000_0000_0000_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelocEntry {
    pub rva: u32,
    pub reloc_type: u16,
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, NtStatus> {
    let end = off.checked_add(2).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if end > buf.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    Ok(u16::from_le_bytes([buf[off], buf[off + 1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, NtStatus> {
    let end = off.checked_add(4).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if end > buf.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    Ok(u32::from_le_bytes([
        buf[off],
        buf[off + 1],
        buf[off + 2],
        buf[off + 3],
    ]))
}

fn read_u64_le(buf: &[u8], off: usize) -> Result<u64, NtStatus> {
    let end = off.checked_add(8).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if end > buf.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    Ok(u64::from_le_bytes([
        buf[off],
        buf[off + 1],
        buf[off + 2],
        buf[off + 3],
        buf[off + 4],
        buf[off + 5],
        buf[off + 6],
        buf[off + 7],
    ]))
}

fn read_cstr(buf: &[u8], rva: u32) -> Result<String, NtStatus> {
    let start = rva as usize;
    if start >= buf.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let mut end = start;
    while end < buf.len() && buf[end] != 0 {
        end += 1;
    }
    if end >= buf.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let bytes = &buf[start..end];
    let s = core::str::from_utf8(bytes).map_err(|_| STATUS_INVALID_IMAGE_FORMAT)?;
    Ok(s.to_string())
}

pub fn parse_base_relocations(
    image_buf: &[u8],
    reloc_rva: u32,
    reloc_size: u32,
) -> Result<Vec<RelocEntry>, NtStatus> {
    let mut entries = Vec::new();
    if reloc_size == 0 {
        return Ok(entries);
    }
    let start = reloc_rva as usize;
    let end = start
        .checked_add(reloc_size as usize)
        .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if end > image_buf.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let mut offset = 0usize;
    while offset < reloc_size as usize {
        let block_start = start
            .checked_add(offset)
            .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        let virtual_address = read_u32_le(image_buf, block_start)?;
        let size_of_block = read_u32_le(
            image_buf,
            block_start
                .checked_add(4)
                .ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
        )?;
        if size_of_block < 8 {
            return Err(STATUS_INVALID_IMAGE_FORMAT);
        }
        let block_end = offset
            .checked_add(size_of_block as usize)
            .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        if block_end > reloc_size as usize {
            return Err(STATUS_INVALID_IMAGE_FORMAT);
        }
        let count = ((size_of_block - 8) / 2) as usize;
        for i in 0..count {
            let entry_off = block_start
                .checked_add(8)
                .ok_or(STATUS_INVALID_IMAGE_FORMAT)?
                .checked_add(i.checked_mul(2).ok_or(STATUS_INVALID_IMAGE_FORMAT)?)
                .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
            let raw = read_u16_le(image_buf, entry_off)?;
            let reloc_type = raw >> 12;
            let reloc_offset = raw & 0x0FFF;
            let rva = virtual_address
                .checked_add(reloc_offset as u32)
                .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
            match reloc_type {
                IMAGE_REL_BASED_ABSOLUTE => {}
                IMAGE_REL_BASED_DIR64 => {
                    entries.push(RelocEntry { rva, reloc_type });
                }
                _ => return Err(STATUS_INVALID_IMAGE_FORMAT),
            }
        }
        offset = block_end;
    }
    Ok(entries)
}

pub fn apply_base_relocations(
    image_buf: &mut [u8],
    entries: &[RelocEntry],
    old_base: u64,
    new_base: u64,
) -> Result<usize, NtStatus> {
    let delta: i128 = new_base as i128 - old_base as i128;
    if delta == 0 {
        return Ok(0);
    }
    let mut count = 0usize;
    for entry in entries {
        if entry.reloc_type != IMAGE_REL_BASED_DIR64 {
            continue;
        }
        let off = entry.rva as usize;
        let end = off.checked_add(8).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        if end > image_buf.len() {
            return Err(STATUS_INVALID_IMAGE_FORMAT);
        }
        let old_val = read_u64_le(image_buf, off)?;
        let new_val_i128 = old_val as i128 + delta;
        let new_val = u64::try_from(new_val_i128).map_err(|_| STATUS_INVALID_IMAGE_FORMAT)?;
        image_buf[off..end].copy_from_slice(&new_val.to_le_bytes());
        count += 1;
    }
    Ok(count)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportTarget {
    Rva(u32),
    Forwarder(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportEntry {
    pub ordinal: u32,
    pub name: Option<String>,
    pub target: ExportTarget,
}

pub fn parse_exports(
    image_buf: &[u8],
    export_rva: u32,
    export_size: u32,
) -> Result<Vec<ExportEntry>, NtStatus> {
    if export_size < 40 {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let start = export_rva as usize;
    let end = start
        .checked_add(export_size as usize)
        .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if end > image_buf.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let _characteristics = read_u32_le(image_buf, start)?;
    let _timestamp = read_u32_le(
        image_buf,
        start.checked_add(4).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let _major = read_u32_le(
        image_buf,
        start.checked_add(8).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let _minor = read_u32_le(
        image_buf,
        start.checked_add(12).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let _name_rva = read_u32_le(
        image_buf,
        start.checked_add(16).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let base = read_u32_le(
        image_buf,
        start.checked_add(20).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let num_functions = read_u32_le(
        image_buf,
        start.checked_add(24).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let num_names = read_u32_le(
        image_buf,
        start.checked_add(28).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let addr_of_functions = read_u32_le(
        image_buf,
        start.checked_add(32).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let addr_of_names = read_u32_le(
        image_buf,
        start.checked_add(36).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let _addr_of_name_ordinals = read_u32_le(
        image_buf,
        start.checked_add(36).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    // Correct last field offset: 36 is addr_of_name_ordinals? Actually layout: 32 functions, 36 names, 40 ordinals.
    // Re-read correctly:
    let addr_of_name_ordinals = read_u32_le(
        image_buf,
        start.checked_add(40).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let _ = addr_of_names;
    let export_end = export_rva
        .checked_add(export_size)
        .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    let mut entries: Vec<ExportEntry> = Vec::new();
    for i in 0..num_functions {
        let fn_off = (addr_of_functions as usize)
            .checked_add(
                (i as usize)
                    .checked_mul(4)
                    .ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
            )
            .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        let func_rva = read_u32_le(image_buf, fn_off)?;
        let target = if func_rva >= export_rva && func_rva < export_end {
            ExportTarget::Forwarder(read_cstr(image_buf, func_rva)?)
        } else {
            ExportTarget::Rva(func_rva)
        };
        let ordinal = base.checked_add(i).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        entries.push(ExportEntry {
            ordinal,
            name: None,
            target,
        });
    }
    for i in 0..num_names {
        let name_off = (addr_of_names as usize)
            .checked_add(
                (i as usize)
                    .checked_mul(4)
                    .ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
            )
            .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        let name_rva = read_u32_le(image_buf, name_off)?;
        let ord_off = (addr_of_name_ordinals as usize)
            .checked_add(
                (i as usize)
                    .checked_mul(2)
                    .ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
            )
            .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        let idx = read_u16_le(image_buf, ord_off)? as usize;
        if idx >= entries.len() {
            return Err(STATUS_INVALID_IMAGE_FORMAT);
        }
        entries[idx].name = Some(read_cstr(image_buf, name_rva)?);
    }
    Ok(entries)
}

pub fn find_export_by_name<'a>(exports: &'a [ExportEntry], name: &str) -> Option<&'a ExportEntry> {
    exports.iter().find(|e| e.name.as_deref() == Some(name))
}

pub fn find_export_by_ordinal(exports: &[ExportEntry], ordinal: u32) -> Option<&ExportEntry> {
    exports.iter().find(|e| e.ordinal == ordinal)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportSymbol {
    Name(String),
    Ordinal(u16),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportModule {
    pub dll_name: String,
    pub iat_rva: u32,
    pub symbols: Vec<ImportSymbol>,
}

pub fn parse_imports(
    image_buf: &[u8],
    import_rva: u32,
    import_size: u32,
) -> Result<Vec<ImportModule>, NtStatus> {
    let mut modules = Vec::new();
    let start = import_rva as usize;
    let end = start
        .checked_add(import_size as usize)
        .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if end > image_buf.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let mut offset = 0usize;
    while offset < import_size as usize {
        let desc_off = start
            .checked_add(offset)
            .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        let original_first_thunk = read_u32_le(image_buf, desc_off)?;
        let _timestamp = read_u32_le(
            image_buf,
            desc_off.checked_add(4).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
        )?;
        let _forwarder = read_u32_le(
            image_buf,
            desc_off.checked_add(8).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
        )?;
        let name_rva = read_u32_le(
            image_buf,
            desc_off
                .checked_add(12)
                .ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
        )?;
        let first_thunk = read_u32_le(
            image_buf,
            desc_off
                .checked_add(16)
                .ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
        )?;
        if original_first_thunk == 0 && name_rva == 0 && first_thunk == 0 {
            break;
        }
        let dll_name = read_cstr(image_buf, name_rva)?;
        let thunk_rva = if original_first_thunk != 0 {
            original_first_thunk
        } else {
            first_thunk
        };
        let mut symbols = Vec::new();
        let mut idx = 0usize;
        loop {
            let thunk_off = (thunk_rva as usize)
                .checked_add(idx.checked_mul(8).ok_or(STATUS_INVALID_IMAGE_FORMAT)?)
                .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
            let val = read_u64_le(image_buf, thunk_off)?;
            if val == 0 {
                break;
            }
            if val & IMAGE_ORDINAL_FLAG64 != 0 {
                symbols.push(ImportSymbol::Ordinal((val & 0xFFFF) as u16));
            } else {
                let by_name_rva = val as u32;
                let _hint = read_u16_le(image_buf, by_name_rva as usize)?;
                let name = read_cstr(
                    image_buf,
                    by_name_rva
                        .checked_add(2)
                        .ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
                )?;
                symbols.push(ImportSymbol::Name(name));
            }
            idx += 1;
        }
        modules.push(ImportModule {
            dll_name,
            iat_rva: first_thunk,
            symbols,
        });
        offset = offset.checked_add(20).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    }
    Ok(modules)
}

pub fn resolve_api_set(dll_name: &str) -> String {
    let lower = dll_name.to_ascii_lowercase();
    if lower.starts_with("api-ms-win-core-file-") {
        return "kernelbase.dll".to_string();
    }
    if lower.starts_with("api-ms-win-core-memory-") {
        return "kernelbase.dll".to_string();
    }
    if lower.starts_with("api-ms-win-core-synch-") {
        return "kernelbase.dll".to_string();
    }
    if lower.starts_with("api-ms-win-core-processthreads-") {
        return "kernelbase.dll".to_string();
    }
    if lower.starts_with("api-ms-win-core-handle-") {
        return "kernelbase.dll".to_string();
    }
    if lower.starts_with("api-ms-win-core-registry-") {
        return "advapi32.dll".to_string();
    }
    if lower.starts_with("api-ms-win-core-console-") {
        return "kernelbase.dll".to_string();
    }
    if lower.starts_with("api-ms-win-core-libraryloader-") {
        return "kernelbase.dll".to_string();
    }
    if lower.starts_with("api-ms-win-core-errorhandling-") {
        return "kernelbase.dll".to_string();
    }
    if lower.starts_with("api-ms-win-crt-") {
        return "ucrtbase.dll".to_string();
    }
    lower
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TlsInfo {
    pub start_raw_data: u64,
    pub end_raw_data: u64,
    pub address_of_index: u64,
    pub callback_vas: Vec<u64>,
    pub size_of_zero_fill: u32,
}

pub fn parse_tls_directory(
    image_buf: &[u8],
    tls_rva: u32,
    image_base: u64,
) -> Result<TlsInfo, NtStatus> {
    let start = tls_rva as usize;
    let end = start.checked_add(40).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
    if end > image_buf.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    let start_raw_data = read_u64_le(image_buf, start)?;
    let end_raw_data = read_u64_le(
        image_buf,
        start.checked_add(8).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let address_of_index = read_u64_le(
        image_buf,
        start.checked_add(16).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let address_of_callbacks = read_u64_le(
        image_buf,
        start.checked_add(24).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let size_of_zero_fill = read_u32_le(
        image_buf,
        start.checked_add(32).ok_or(STATUS_INVALID_IMAGE_FORMAT)?,
    )?;
    let mut callback_vas = Vec::new();
    if address_of_callbacks != 0 {
        let rva = address_of_callbacks
            .checked_sub(image_base)
            .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        let mut idx = 0usize;
        while idx < 64 {
            let off = (rva as usize)
                .checked_add(idx.checked_mul(8).ok_or(STATUS_INVALID_IMAGE_FORMAT)?)
                .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
            let val = read_u64_le(image_buf, off)?;
            if val == 0 {
                break;
            }
            callback_vas.push(val);
            idx += 1;
        }
    }
    Ok(TlsInfo {
        start_raw_data,
        end_raw_data,
        address_of_index,
        callback_vas,
        size_of_zero_fill,
    })
}

/// Extract the TLS raw data bytes between `start_raw_data` and
/// `end_raw_data` (virtual addresses) from the image buffer. The
/// caller copies them to the TLS slot area and then zero-fills
/// `info.size_of_zero_fill` bytes.
pub fn extract_tls_raw_data(
    image_buf: &[u8],
    info: &TlsInfo,
    image_base: u64,
) -> Result<Vec<u8>, NtStatus> {
    let start_rva = info
        .start_raw_data
        .checked_sub(image_base)
        .ok_or(STATUS_INVALID_IMAGE_FORMAT)? as usize;
    let end_rva = info
        .end_raw_data
        .checked_sub(image_base)
        .ok_or(STATUS_INVALID_IMAGE_FORMAT)? as usize;
    if start_rva > end_rva || end_rva > image_buf.len() {
        return Err(STATUS_INVALID_IMAGE_FORMAT);
    }
    Ok(image_buf[start_rva..end_rva].to_vec())
}

pub fn bind_iat(
    image_buf: &mut [u8],
    module: &ImportModule,
    resolver: &dyn Fn(&str, &ImportSymbol) -> Option<u64>,
) -> Result<usize, NtStatus> {
    let host_dll = resolve_api_set(&module.dll_name);
    let mut count = 0usize;
    for (idx, sym) in module.symbols.iter().enumerate() {
        let addr = resolver(&host_dll, sym).ok_or(STATUS_OBJECT_NAME_NOT_FOUND)?;
        let off = (module.iat_rva as usize)
            .checked_add(idx.checked_mul(8).ok_or(STATUS_INVALID_IMAGE_FORMAT)?)
            .ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        let end = off.checked_add(8).ok_or(STATUS_INVALID_IMAGE_FORMAT)?;
        if end > image_buf.len() {
            return Err(STATUS_INVALID_IMAGE_FORMAT);
        }
        image_buf[off..end].copy_from_slice(&addr.to_le_bytes());
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn write_u32(buf: &mut [u8], off: usize, v: u32) {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn write_u64(buf: &mut [u8], off: usize, v: u64) {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }
    fn write_u16(buf: &mut [u8], off: usize, v: u16) {
        buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn write_cstr(buf: &mut [u8], off: usize, s: &str) {
        buf[off..off + s.len()].copy_from_slice(s.as_bytes());
        buf[off + s.len()] = 0;
    }

    #[test]
    fn reloc_parse_and_apply_dir64() {
        let mut buf = vec![0u8; 0x2000];
        // reloc at 0x1000, one block: VA 0x1000, size 12, entries: DIR64 at 0x10, ABSOLUTE at 0x20
        write_u32(&mut buf, 0x1000, 0x1000);
        write_u32(&mut buf, 0x1004, 12);
        write_u16(&mut buf, 0x1008, (10 << 12) | 0x10);
        write_u16(&mut buf, 0x100A, 0x20);
        let entries = parse_base_relocations(&buf, 0x1000, 12).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].rva, 0x1010);
        write_u64(&mut buf, 0x1010, 0x140001010);
        let n = apply_base_relocations(&mut buf, &entries, 0x140000000, 0x150000000).unwrap();
        assert_eq!(n, 1);
        assert_eq!(read_u64_le(&buf, 0x1010).unwrap(), 0x150001010);
        // negative delta
        let n = apply_base_relocations(&mut buf, &entries, 0x150000000, 0x140000000).unwrap();
        assert_eq!(n, 1);
        assert_eq!(read_u64_le(&buf, 0x1010).unwrap(), 0x140001010);
        // zero delta
        assert_eq!(
            apply_base_relocations(&mut buf, &entries, 0x140000000, 0x140000000).unwrap(),
            0
        );
    }

    #[test]
    fn reloc_rejects_malformed_block_and_oob() {
        let mut buf = vec![0u8; 0x2000];
        write_u32(&mut buf, 0x1000, 0x1000);
        write_u32(&mut buf, 0x1004, 4);
        assert!(parse_base_relocations(&buf, 0x1000, 4).is_err());
        write_u32(&mut buf, 0x1004, 100);
        assert!(parse_base_relocations(&buf, 0x1000, 12).is_err());
        assert!(parse_base_relocations(&buf, 0x1FF0, 0x20).is_err());
        // unknown type
        write_u32(&mut buf, 0x1004, 10);
        write_u16(&mut buf, 0x1008, (3 << 12) | 0x10);
        assert!(parse_base_relocations(&buf, 0x1000, 10).is_err());
    }

    #[test]
    fn export_parse_and_forwarder_detection() {
        let mut buf = vec![0u8; 0x2000];
        let export_rva = 0x1000u32;
        // directory 40 bytes at 0x1000
        write_u32(&mut buf, 0x1000 + 20, 1); // base
        write_u32(&mut buf, 0x1000 + 24, 2); // num_functions
        write_u32(&mut buf, 0x1000 + 28, 2); // num_names
        write_u32(&mut buf, 0x1000 + 32, 0x1100); // addr_of_functions
        write_u32(&mut buf, 0x1000 + 36, 0x1110); // addr_of_names
        write_u32(&mut buf, 0x1000 + 40, 0x1120); // addr_of_name_ordinals
                                                  // functions: 0x2000 (real), 0x1200 (forwarder inside export range)
        write_u32(&mut buf, 0x1100, 0x2000);
        write_u32(&mut buf, 0x1104, 0x1200);
        // names
        write_u32(&mut buf, 0x1110, 0x1300);
        write_u32(&mut buf, 0x1114, 0x1310);
        write_u16(&mut buf, 0x1120, 0);
        write_u16(&mut buf, 0x1122, 1);
        write_cstr(&mut buf, 0x1300, "FuncA");
        write_cstr(&mut buf, 0x1310, "FuncB");
        write_cstr(&mut buf, 0x1200, "OTHER.FuncB");
        let exports = parse_exports(&buf, export_rva, 0x1000).unwrap();
        assert_eq!(exports.len(), 2);
        assert_eq!(exports[0].name.as_deref(), Some("FuncA"));
        assert_eq!(exports[0].target, ExportTarget::Rva(0x2000));
        assert_eq!(
            exports[1].target,
            ExportTarget::Forwarder("OTHER.FuncB".to_string())
        );
        assert!(find_export_by_name(&exports, "FuncA").is_some());
        assert!(find_export_by_ordinal(&exports, 2).is_some());
    }

    #[test]
    fn import_parse_and_bind_with_api_set() {
        let mut buf = vec![0u8; 0x3000];
        let import_rva = 0x1000u32;
        // descriptor at 0x1000
        write_u32(&mut buf, 0x1000, 0x1100); // original_first_thunk
        write_u32(&mut buf, 0x1000 + 12, 0x1200); // name
        write_u32(&mut buf, 0x1000 + 16, 0x1300); // first_thunk
                                                  // null descriptor
        write_u32(&mut buf, 0x1014, 0);
        write_u32(&mut buf, 0x1014 + 12, 0);
        write_u32(&mut buf, 0x1014 + 16, 0);
        write_cstr(&mut buf, 0x1200, "api-ms-win-core-file-l1-1-0.dll");
        // ILT: name thunk -> 0x1400, ordinal thunk, 0
        write_u64(&mut buf, 0x1100, 0x1400);
        write_u64(&mut buf, 0x1108, IMAGE_ORDINAL_FLAG64 | 42);
        write_u64(&mut buf, 0x1110, 0);
        write_u16(&mut buf, 0x1400, 0);
        write_cstr(&mut buf, 0x1402, "CreateFile");
        let modules = parse_imports(&buf, import_rva, 0x40).unwrap();
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].dll_name, "api-ms-win-core-file-l1-1-0.dll");
        assert_eq!(modules[0].symbols.len(), 2);
        assert_eq!(
            modules[0].symbols[0],
            ImportSymbol::Name("CreateFile".to_string())
        );
        assert_eq!(modules[0].symbols[1], ImportSymbol::Ordinal(42));
        // bind
        let resolver = |dll: &str, sym: &ImportSymbol| -> Option<u64> {
            if dll == "kernelbase.dll" {
                match sym {
                    ImportSymbol::Name(n) if n == "CreateFile" => Some(0x7FF00000),
                    ImportSymbol::Ordinal(42) => Some(0x7FF00100),
                    _ => None,
                }
            } else {
                None
            }
        };
        let n = bind_iat(&mut buf, &modules[0], &resolver).unwrap();
        assert_eq!(n, 2);
        assert_eq!(read_u64_le(&buf, 0x1300).unwrap(), 0x7FF00000);
        assert_eq!(read_u64_le(&buf, 0x1308).unwrap(), 0x7FF00100);
    }

    #[test]
    fn tls_parse_collects_callbacks_in_order() {
        let mut buf = vec![0u8; 0x2000];
        let tls_rva = 0x1000u32;
        let image_base = 0x140000000u64;
        write_u64(&mut buf, 0x1000, 0x1000);
        write_u64(&mut buf, 0x1008, 0x1010);
        write_u64(&mut buf, 0x1010, 0x2000);
        write_u64(&mut buf, 0x1018, image_base + 0x1200);
        write_u32(&mut buf, 0x1020, 16);
        write_u64(&mut buf, 0x1200, image_base + 0x2000);
        write_u64(&mut buf, 0x1208, image_base + 0x2010);
        write_u64(&mut buf, 0x1210, 0);
        let info = parse_tls_directory(&buf, tls_rva, image_base).unwrap();
        assert_eq!(
            info.callback_vas,
            vec![image_base + 0x2000, image_base + 0x2010]
        );
        assert_eq!(info.size_of_zero_fill, 16);
    }

    #[test]
    fn tls_extract_raw_data_and_zero_fill() {
        let mut buf = vec![0u8; 0x2000];
        let tls_rva = 0x1000u32;
        let image_base = 0x140000000u64;
        write_u64(&mut buf, 0x1000, image_base + 0x1800);
        write_u64(&mut buf, 0x1008, image_base + 0x1810);
        write_u64(&mut buf, 0x1010, 0);
        write_u32(&mut buf, 0x1020, 8);
        buf[0x1800] = 0xAA;
        buf[0x1808] = 0xBB;
        let info = parse_tls_directory(&buf, tls_rva, image_base).unwrap();
        let raw = extract_tls_raw_data(&buf, &info, image_base).unwrap();
        assert_eq!(raw.len(), 16);
        assert_eq!(raw[0], 0xAA);
        assert_eq!(raw[8], 0xBB);
        assert_eq!(info.size_of_zero_fill, 8);
    }

    #[test]
    fn api_set_resolution() {
        assert_eq!(
            resolve_api_set("api-ms-win-core-file-l1-1-0.dll"),
            "kernelbase.dll"
        );
        assert_eq!(
            resolve_api_set("api-ms-win-core-registry-l1-1-0.dll"),
            "advapi32.dll"
        );
        assert_eq!(
            resolve_api_set("api-ms-win-crt-runtime-l1-1-0.dll"),
            "ucrtbase.dll"
        );
        assert_eq!(resolve_api_set("KERNEL32.DLL"), "kernel32.dll");
        assert_eq!(resolve_api_set("ntdll.dll"), "ntdll.dll");
    }
}
