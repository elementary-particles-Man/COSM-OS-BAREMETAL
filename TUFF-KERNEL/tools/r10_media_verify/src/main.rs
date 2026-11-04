use std::{env, fs::File, io::{self, Read}, path::Path};
use tuff_kernel::storage::commit_evidence::CommitEvidence;

const MEDIA_BYTES: u64 = 67_108_864;
const RECORD_BYTES: usize = 4096;
const EVIDENCE_LBA: u64 = 2048;
const EVIDENCE_SLOTS: u64 = 8;

fn read_all(path: &str) -> io::Result<Vec<u8>> {
    let metadata = std::fs::metadata(path)?;
    if metadata.len() != MEDIA_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{}: size {}", path, metadata.len())));
    }
    let mut file = File::open(path)?;
    let mut bytes = Vec::with_capacity(MEDIA_BYTES as usize);
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn evidence(path: &str) -> io::Result<()> {
    let bytes = read_all(path)?;
    let mut found = Vec::new();
    for slot in 0..EVIDENCE_SLOTS {
        let offset = ((EVIDENCE_LBA + slot * 8) * 512) as usize;
        let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "evidence range"))?;
        if let Ok(decoded) = CommitEvidence::decode(record) {
            found.push(decoded);
        }
    }
    println!("{} evidence_records={}", path, found.len());
    for record in found {
        println!(
            "data_id={} generation={} transaction={} fmc_lba={} digest={:02x?}",
            record.data_id.0,
            record.generation,
            record.transaction_id,
            record.fmc_lba,
            record.digest()
        );
    }
    Ok(())
}

fn compare(before: &str, after: &str) -> io::Result<()> {
    let before = read_all(before)?;
    let after = read_all(after)?;
    if before == after {
        println!("BYTE_EQUAL");
        return Ok(());
    }
    let offset = before.iter().zip(after.iter()).position(|(a, b)| a != b)
        .unwrap_or(before.len().min(after.len()));
    Err(io::Error::new(io::ErrorKind::InvalidData, format!(
        "BYTE_DIFFERENT offset={} before={:02x} after={:02x}",
        offset, before[offset], after[offset]
    )))
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("evidence") if args.len() >= 3 => evidence(&args[2]),
        Some("compare") if args.len() >= 4 => compare(&args[2], &args[3]),
        _ => {
            eprintln!("usage: {} evidence MEDIA | compare BEFORE AFTER", Path::new(&args[0]).display());
            Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid arguments"))
        }
    }
}
