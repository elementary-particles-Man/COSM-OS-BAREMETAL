use std::{
    env,
    fs::File,
    io::{self, Read},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};
use tuff_kernel::storage::commit_evidence::CommitEvidence;

const MEDIA_BYTES: u64 = 67_108_864;
const RECORD_BYTES: usize = 4096;
const EVIDENCE_LBA: u64 = 2048;
const EVIDENCE_SLOTS: u64 = 8;

fn read_all(path: &str) -> io::Result<Vec<u8>> {
    let metadata = std::fs::metadata(path)?;
    if metadata.len() != MEDIA_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: size {}", path, metadata.len()),
        ));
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
    let offset = before
        .iter()
        .zip(after.iter())
        .position(|(a, b)| a != b)
        .unwrap_or(before.len().min(after.len()));
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        format!(
            "BYTE_DIFFERENT offset={} before={:02x} after={:02x}",
            offset, before[offset], after[offset]
        ),
    ))
}

fn wait_for_file(path: &str) -> io::Result<String> {
    for _ in 0..300 {
        if let Ok(value) = std::fs::read_to_string(path) {
            return Ok(value.trim().to_owned());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        format!("missing {}", path),
    ))
}

fn r11_reader(root: &str, target: &str) -> io::Result<()> {
    let marker = "P3_P5_READER_ONLY_COMPLETED";
    let serial = format!("{}/qemu_serial.log", root);
    let pid_file = format!("{}/r11-qemu.pid", target);
    let status_file = format!("{}/r11-qemu.status", target);
    let mut before = Vec::new();
    for index in 0..3 {
        let media = format!("{}/storage-qemu-p3-p5-{}.raw", target, index);
        let snapshot = format!("{}/r11-before-{}.raw", target, index);
        let bytes = read_all(&media)?;
        std::fs::write(&snapshot, &bytes)?;
        before.push((snapshot, media));
    }
    let mut child = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("CARGO_TARGET_DIR", target)
        .env("STORAGE_PROBE", "p3-p5-reader")
        .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let qemu_pid: i32 = wait_for_file(&pid_file)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad QEMU PID"))?;
    for _ in 0..600 {
        if std::fs::read_to_string(&serial)
            .map(|s| s.contains(marker))
            .unwrap_or(false)
        {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    if !std::fs::read_to_string(&serial)
        .map(|s| s.contains(marker))
        .unwrap_or(false)
    {
        let _ = child.kill();
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "reader marker not captured",
        ));
    }
    let kill_status = Command::new("kill")
        .args(["-KILL", &qemu_pid.to_string()])
        .status()?;
    if !kill_status.success() {
        return Err(io::Error::new(io::ErrorKind::Other, "SIGKILL failed"));
    }
    let _ = child.wait()?;
    let termination = wait_for_file(&status_file)?;
    println!(
        "qemu_pid={} marker={} sigkill_sent=true wait_status={} termination_signal={}",
        qemu_pid,
        marker,
        termination,
        if termination == "137" { 9 } else { -1 }
    );
    if termination != "137" {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "QEMU did not terminate by SIGKILL",
        ));
    }
    for (snapshot, media) in before {
        compare(&snapshot, &media)?;
    }
    println!("CCR10=COMPLETE_PASS");
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("evidence") if args.len() >= 3 => evidence(&args[2]),
        Some("compare") if args.len() >= 4 => compare(&args[2], &args[3]),
        Some("r11-reader") if args.len() >= 4 => r11_reader(&args[2], &args[3]),
        _ => {
            eprintln!("usage: {} evidence MEDIA | compare BEFORE AFTER | r11-reader KERNEL_ROOT TARGET_DIR", Path::new(&args[0]).display());
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid arguments",
            ))
        }
    }
}
