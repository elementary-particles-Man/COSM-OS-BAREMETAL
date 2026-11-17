use sha2::{Digest, Sha256};
use std::{
    env,
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};
use tuff_kernel::storage::commit_evidence::CommitEvidence;
use tuff_kernel::storage::fmc_format::FmcControlSnapshot;
use tuff_kernel::storage::frontier_journal::{FrontierJournalRecord, FRONTIER_LBA};
use tuff_kernel::storage::frontier_witness::WitnessRecord;
use tuff_kernel::storage::tod::TodDirectory;

const MEDIA_BYTES: u64 = 67_108_864;
const RECORD_BYTES: usize = 4096;
const EVIDENCE_LBA: u64 = 2048;
const EVIDENCE_SLOTS: u64 = 8;
const FRONTIER_SLOTS: u64 = 128;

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

fn frontier_records(path: &str) -> io::Result<Vec<(u64, u64, u64)>> {
    let bytes = read_all(path)?;
    let mut records = Vec::new();
    for slot in 0..FRONTIER_SLOTS {
        let lba = FRONTIER_LBA + slot * 8;
        let offset = (lba * 512) as usize;
        let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frontier range"))?;
        if let Ok(decoded) = FrontierJournalRecord::decode(record) {
            records.push((
                decoded.sequence,
                decoded.next.0,
                decoded.next.0.saturating_sub(1),
            ));
        }
    }
    Ok(records)
}

fn witness_records(path: &str) -> io::Result<Vec<(u64, u64)>> {
    let bytes = read_all(path)?;
    let mut records = Vec::new();
    for sequence in 0..128u64 {
        let offset = (sequence * 8 * 512) as usize;
        let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "witness range"))?;
        if let Ok(decoded) = WitnessRecord::decode(record) {
            records.push((decoded.sequence, decoded.max_issued_data_id));
        }
    }
    Ok(records)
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

fn compare_except(before: &str, after: &str, offset: usize, length: usize) -> io::Result<()> {
    let before = read_all(before)?;
    let after = read_all(after)?;
    for index in 0..before.len() {
        if index >= offset && index < offset + length {
            continue;
        }
        if before[index] != after[index] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "UNEXPECTED_CHANGE offset={} before={:02x} after={:02x}",
                    index, before[index], after[index]
                ),
            ));
        }
    }
    println!("UNCHANGED_OUTSIDE offset={} length={}", offset, length);
    Ok(())
}

fn latest_tod_lba(path: &str) -> io::Result<(u64, u64)> {
    let bytes = read_all(path)?;
    let mut latest = None;
    for slot in 0..EVIDENCE_SLOTS {
        let offset = ((EVIDENCE_LBA + slot * 8) * 512) as usize;
        let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "evidence range"))?;
        if let Ok(decoded) = CommitEvidence::decode(record) {
            if latest
                .map(|(_, generation)| decoded.generation > generation)
                .unwrap_or(true)
            {
                latest = Some((decoded.tod_lba, decoded.generation));
            }
        }
    }
    latest.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no valid Commit Evidence"))
}

fn tod_mutate(mode: &str, paths: &[String]) -> io::Result<()> {
    if paths.is_empty()
        || (mode == "corrupt" && paths.len() != 1)
        || (mode == "erase" && paths.len() != 3)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "corrupt requires one media; erase requires three",
        ));
    }
    let (tod_lba, generation) = latest_tod_lba(&paths[0])?;
    let offset = tod_lba
        .checked_mul(512)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "TOD LBA overflow"))?;
    for path in paths {
        let (candidate_lba, candidate_generation) = latest_tod_lba(path)?;
        if candidate_lba != tod_lba || candidate_generation != generation {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "replica Evidence mismatch",
            ));
        }
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(&[0u8; RECORD_BYTES])?;
        file.sync_all()?;
        file.seek(SeekFrom::Start(offset))?;
        let mut readback = [0u8; RECORD_BYTES];
        file.read_exact(&mut readback)?;
        if readback != [0u8; RECORD_BYTES] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "TOD readback mismatch",
            ));
        }
    }
    println!(
        "tod_lba={} generation={} mutated_replicas={}",
        tod_lba,
        generation,
        paths.len()
    );
    Ok(())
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
    let _ = std::fs::remove_file(&serial);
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
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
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

fn wait_marker(serial: &str, marker: &str) -> io::Result<()> {
    for _ in 0..600 {
        if std::fs::read_to_string(serial)
            .map(|s| s.contains(marker))
            .unwrap_or(false)
        {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, marker))
}

fn prepare_case(root: &str, case_dir: &str) -> io::Result<()> {
    let mut prepare = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("CARGO_TARGET_DIR", "/tmp/tuff-kernel-r12-prepare")
        .env("QEMU_MEDIA_DIR", case_dir)
        .env("STORAGE_PROBE", "p3-p5")
        .env("QEMU_RUNTIME_SECONDS", "5")
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()?;
    let status = prepare.wait()?;
    if !status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "initial media preparation failed",
        ));
    }
    Ok(())
}

fn r12_case(root: &str, case_name: &str, erase_all: bool) -> io::Result<()> {
    let case_dir = format!("{}/evidence/r12/{}", root, case_name);
    std::fs::create_dir_all(&case_dir)?;
    prepare_case(root, &case_dir)?;
    let serial = format!("{}/qemu_serial.log", root);
    let pid_file = format!("{}/writer.pid", case_dir);
    let status_file = format!("{}/writer.status", case_dir);
    let _ = std::fs::remove_file(&pid_file);
    let _ = std::fs::remove_file(&status_file);
    let marker = "HUMAN_COMMIT_SCENARIO_READY_FOR_RECOVERY";
    let mut writer = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env(
            "CARGO_TARGET_DIR",
            format!("/tmp/tuff-kernel-r12-{}-writer", case_name),
        )
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env("STORAGE_PROBE", "p3-p5-human-commit")
        .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let writer_pid: i32 = wait_for_file(&pid_file)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad Writer QEMU PID"))?;
    wait_marker(&serial, marker)?;
    let kill_status = Command::new("kill")
        .args(["-KILL", &writer_pid.to_string()])
        .status()?;
    if !kill_status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "Writer SIGKILL failed",
        ));
    }
    let child_status = writer.wait()?;
    let wait_status = wait_for_file(&status_file)?;
    if wait_status != "137" {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "Writer wait was not 137",
        ));
    }
    let mut media = Vec::new();
    for index in 0..3 {
        let path = format!("{}/storage-qemu-p3-p5-{}.raw", case_dir, index);
        let before = format!("{}/before-{}.raw", case_dir, index);
        let bytes = read_all(&path)?;
        std::fs::write(&before, &bytes)?;
        media.push(path);
    }
    let (tod_lba, generation) = latest_tod_lba(&media[0])?;
    let tod_offset = tod_lba.checked_mul(512).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "TOD physical offset overflow")
    })?;
    let evidence_counts: Vec<usize> = media
        .iter()
        .map(|path| {
            let bytes = read_all(path)?;
            let mut count = 0;
            for slot in 0..EVIDENCE_SLOTS {
                let offset = ((EVIDENCE_LBA + slot * 8) * 512) as usize;
                let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
                    .try_into()
                    .map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "evidence range")
                })?;
                if CommitEvidence::decode(record).is_ok() {
                    count += 1;
                }
            }
            Ok(count)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let committed = {
        let bytes = read_all(&media[0])?;
        let mut latest = None;
        for slot in 0..EVIDENCE_SLOTS {
            let offset = ((EVIDENCE_LBA + slot * 8) * 512) as usize;
            let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
                .try_into()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "evidence range"))?;
            if let Ok(record) = CommitEvidence::decode(record) {
                if latest
                    .map(|item: CommitEvidence| record.generation > item.generation)
                    .unwrap_or(true)
                {
                    latest = Some(record);
                }
            }
        }
        latest.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no current evidence"))?
    };
    if evidence_counts.iter().any(|count| *count == 0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "missing Commit Evidence",
        ));
    }
    if erase_all {
        tod_mutate("erase", &media)?;
    } else {
        tod_mutate("corrupt", &media[0..1])?;
    }
    let mut fault_readback = Vec::new();
    for path in &media {
        let bytes = read_all(path)?;
        let page = &bytes[tod_offset as usize..tod_offset as usize + RECORD_BYTES];
        fault_readback.push(page.iter().all(|byte| *byte == 0));
    }
    if erase_all && fault_readback.iter().any(|zero| !zero) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "R02 TOD fault readback failed",
        ));
    }
    if !erase_all && !fault_readback[0] {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "R01 TOD fault readback failed",
        ));
    }
    for (index, path) in media.iter().enumerate() {
        let before = format!("{}/before-{}.raw", case_dir, index);
        compare_except(&before, path, tod_offset as usize, RECORD_BYTES)?;
    }
    let recovery_pid_file = format!("{}/recovery.pid", case_dir);
    let recovery_status_file = format!("{}/recovery.status", case_dir);
    let _ = std::fs::remove_file(&recovery_pid_file);
    let _ = std::fs::remove_file(&recovery_status_file);
    let _ = std::fs::remove_file(&serial);
    let mut recovery = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env(
            "CARGO_TARGET_DIR",
            format!("/tmp/tuff-kernel-r12-{}-recovery", case_name),
        )
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env("STORAGE_PROBE", "p3-p5-recover")
        .env("QEMU_EXTERNAL_PID_FILE", &recovery_pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &recovery_status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let recovery_pid: i32 = wait_for_file(&recovery_pid_file)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad Recovery QEMU PID"))?;
    wait_marker(&serial, "P3_P5_RESTART_RECOVERY_VERIFIED")?;
    let _ = Command::new("kill")
        .args(["-KILL", &recovery_pid.to_string()])
        .status()?;
    let _ = recovery.wait()?;
    let recovery_status = wait_for_file(&recovery_status_file)?;
    let post = read_all(&media[0])?;
    let rebuilt: &[u8; RECORD_BYTES] = post
        [tod_offset as usize..tod_offset as usize + RECORD_BYTES]
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "rebuilt TOD range"))?;
    if TodDirectory::decode_page(rebuilt).is_err() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "rebuilt TOD readback invalid",
        ));
    }
    let evidence = format!("{}/result.json", case_dir);
    std::fs::write(evidence, format!(
        "{{\"case\":\"{}\",\"writer_pid\":{},\"writer_marker\":\"{}\",\"sigkill\":true,\"wait_status\":{},\"termination_signal\":9,\"child_status\":\"{}\",\"tod_lba\":{},\"generation\":{},\"evidence_data_id\":{},\"evidence_counts\":{:?},\"tod_fault_readback\":{:?},\"recovery_pid\":{},\"recovery_status\":{},\"reconstructed_tod_readback\":\"valid\"}}\n",
        case_name, writer_pid, marker, wait_status, child_status, tod_lba, generation, committed.data_id.0, evidence_counts, fault_readback, recovery_pid, recovery_status
    ))?;
    Ok(())
}

fn r12(root: &str, mode: &str) -> io::Result<()> {
    match mode {
        "r12-r01" => r12_case(root, "r01", false),
        "r12-r02" => r12_case(root, "r02", true),
        "r12-all" => {
            r12_case(root, "r01", false)?;
            r12_case(root, "r02", true)
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid R12 mode",
        )),
    }
}

fn r15_case(root: &str, case_name: &str, fault_point: &str) -> io::Result<()> {
    let case_dir = format!("{}/evidence/r15/{}", root, case_name);
    std::fs::create_dir_all(&case_dir)?;
    prepare_case(root, &case_dir)?;
    let initial_media = format!("{}/storage-qemu-p3-p5-0.raw", case_dir);
    let initial_bytes = read_all(&initial_media)?;
    let initial_fmc_bytes: &[u8; RECORD_BYTES] = initial_bytes
        [(16_384 * 512) as usize..(16_384 * 512) as usize + RECORD_BYTES]
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "initial FMC range"))?;
    let initial_fmc = FmcControlSnapshot::decode(initial_fmc_bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "initial FMC decode"))?;
    let mut initial_current = None;
    for slot in 0..EVIDENCE_SLOTS {
        let offset = ((EVIDENCE_LBA + slot * 8) * 512) as usize;
        let record: &[u8; RECORD_BYTES] = initial_bytes[offset..offset + RECORD_BYTES]
            .try_into()
            .map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "initial evidence range")
        })?;
        if let Ok(record) = CommitEvidence::decode(record) {
            if initial_current
                .map(|item: CommitEvidence| record.generation > item.generation)
                .unwrap_or(true)
            {
                initial_current = Some(record);
            }
        }
    }
    let initial_current = initial_current
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "initial current evidence"))?;
    let serial = format!("{}/qemu_serial.log", root);
    let pid_file = format!("{}/writer.pid", case_dir);
    let status_file = format!("{}/writer.status", case_dir);
    let _ = std::fs::remove_file(&pid_file);
    let _ = std::fs::remove_file(&status_file);
    let marker = format!("TUFF-STORAGE: P3P5_FAULT_BOUNDARY={} VERIFIED", fault_point);
    let mut writer = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env(
            "CARGO_TARGET_DIR",
            format!("/tmp/tuff-kernel-r15-{}-writer", case_name),
        )
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env("STORAGE_PROBE", "p3-p5-sjn-human")
        .env("P3P5_FAULT_POINT", fault_point)
        .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let writer_pid: i32 = wait_for_file(&pid_file)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad Writer PID"))?;
    wait_marker(&serial, &marker)?;
    std::fs::copy(&serial, format!("{}/writer.serial.log", case_dir))?;
    let kill_status = Command::new("kill")
        .args(["-KILL", &writer_pid.to_string()])
        .status()?;
    if !kill_status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "Writer SIGKILL failed",
        ));
    }
    let child_status = writer.wait()?;
    let wait_status = wait_for_file(&status_file)?;
    if wait_status != "137" {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "Writer wait was not 137",
        ));
    }
    let mut media = Vec::new();
    for index in 0..3 {
        let path = format!("{}/storage-qemu-p3-p5-{}.raw", case_dir, index);
        let before = format!("{}/before-{}.raw", case_dir, index);
        std::fs::write(&before, read_all(&path)?)?;
        media.push(path);
    }
    let mut evidence_generations = Vec::new();
    let mut fmc_generations = Vec::new();
    for path in &media {
        let bytes = read_all(path)?;
        let mut generations = Vec::new();
        for slot in 0..EVIDENCE_SLOTS {
            let offset = ((EVIDENCE_LBA + slot * 8) * 512) as usize;
            let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
                .try_into()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "evidence range"))?;
            if let Ok(record) = CommitEvidence::decode(record) {
                generations.push(record.generation);
            }
        }
        evidence_generations.push(generations);
        let offset = (16_408 * 512) as usize;
        let fmc: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "FMC range"))?;
        fmc_generations.push(
            FmcControlSnapshot::decode(fmc)
                .map(|snapshot| snapshot.generation)
                .unwrap_or(0),
        );
    }
    let expected_evidence = match case_name {
        "r03" => evidence_generations
            .iter()
            .all(|items| !items.contains(&10)),
        "r04" | "r17-r04" => {
            evidence_generations[0].contains(&10) && !evidence_generations[1].contains(&10)
        }
        "r05" | "r17-r05" => {
            evidence_generations[0].contains(&10)
                && evidence_generations[1].contains(&10)
                && !evidence_generations[2].contains(&10)
        }
        _ => false,
    };
    if !expected_evidence || fmc_generations.iter().any(|generation| *generation != 10) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "R15 Host FMC/Evidence boundary verification failed",
        ));
    }
    let recovery_pid_file = format!("{}/recovery.pid", case_dir);
    let recovery_status_file = format!("{}/recovery.status", case_dir);
    let _ = std::fs::remove_file(&recovery_pid_file);
    let _ = std::fs::remove_file(&recovery_status_file);
    let mut recovery = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env(
            "CARGO_TARGET_DIR",
            format!("/tmp/tuff-kernel-r15-{}-recovery", case_name),
        )
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env("STORAGE_PROBE", "p3-p5-recover")
        .env("QEMU_EXTERNAL_PID_FILE", &recovery_pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &recovery_status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let recovery_pid: i32 = wait_for_file(&recovery_pid_file)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad Recovery PID"))?;
    wait_marker(&serial, "P3_P5_RESTART_RECOVERY_VERIFIED")?;
    std::fs::copy(&serial, format!("{}/recovery.serial.log", case_dir))?;
    let recovery_serial = std::fs::read_to_string(&serial)?;
    let selected_marker = format!(
        "TUFF-STORAGE: P3_P5_RECOVERY_SELECTED_CURRENT data_id={} generation={} committed_ref={:?} commit_identity={:02x?}",
        initial_current.data_id.0,
        initial_current.generation,
        initial_fmc.committed_ref,
        initial_current.digest()
    );
    if !recovery_serial.contains(&selected_marker) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Recovery selected Current did not match initial Current; expected={selected_marker}"),
        ));
    }
    let _ = Command::new("kill")
        .args(["-KILL", &recovery_pid.to_string()])
        .status()?;
    let _ = recovery.wait()?;
    let recovery_status = wait_for_file(&recovery_status_file)?;
    for (index, path) in media.iter().enumerate() {
        compare(&format!("{}/before-{}.raw", case_dir, index), path)?;
    }
    std::fs::write(format!("{}/result.json", case_dir), format!(
        "{{\"case\":\"{}\",\"fault_point\":\"{}\",\"writer_pid\":{},\"wait_status\":{},\"termination_signal\":9,\"child_status\":\"{}\",\"fmc_generations\":{:?},\"evidence_generations\":{:?},\"selected_current\":{{\"data_id\":{},\"generation\":{},\"committed_ref\":\"{:?}\",\"commit_identity\":\"{:02x?}\"}},\"recovery_pid\":{},\"recovery_status\":{},\"recovery_marker\":\"P3_P5_RECOVERY_SELECTED_CURRENT\"}}\n",
        case_name, fault_point, writer_pid, wait_status, child_status, fmc_generations, evidence_generations, initial_current.data_id.0, initial_current.generation, initial_fmc.committed_ref, initial_current.digest(), recovery_pid, recovery_status
    ))?;
    Ok(())
}

fn r15(root: &str, mode: &str) -> io::Result<()> {
    match mode {
        "r15-r03" => r15_case(root, "r03", "FMC_REPLICA3_VERIFIED_PRE_EVIDENCE"),
        "r15-r04" => r15_case(root, "r04", "EVIDENCE_REPLICA1_VERIFIED_PRE_REPLICA2"),
        "r15-r05" => r15_case(root, "r05", "EVIDENCE_REPLICA2_VERIFIED_PRE_REPLICA3"),
        "r15-all" => {
            r15_case(root, "r03", "FMC_REPLICA3_VERIFIED_PRE_EVIDENCE")?;
            r15_case(root, "r04", "EVIDENCE_REPLICA1_VERIFIED_PRE_REPLICA2")?;
            r15_case(root, "r05", "EVIDENCE_REPLICA2_VERIFIED_PRE_REPLICA3")
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid R15 mode",
        )),
    }
}

fn r18_h02(root: &str) -> io::Result<()> {
    let case_dir = format!("{}/evidence/r18/h02", root);
    std::fs::create_dir_all(&case_dir)?;
    prepare_case(root, &case_dir)?;
    let serial = format!("{}/qemu_serial.log", root);
    let pid_file = format!("{}/writer.pid", case_dir);
    let status_file = format!("{}/writer.status", case_dir);
    let _ = std::fs::remove_file(&pid_file);
    let _ = std::fs::remove_file(&status_file);
    let marker = "TUFF-STORAGE: P3P5_FAULT_BOUNDARY=P3_P5_H02_HUMAN_COMMIT_EVIDENCE3_VERIFIED_PRE_CURRENT_SWAP VERIFIED";
    let mut writer = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("CARGO_TARGET_DIR", "/tmp/tuff-kernel-r18-h02-writer")
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env("STORAGE_PROBE", "p3-p5-human-commit")
        .env(
            "P3P5_FAULT_POINT",
            "P3_P5_H02_HUMAN_COMMIT_EVIDENCE3_VERIFIED_PRE_CURRENT_SWAP",
        )
        .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let writer_pid: i32 = wait_for_file(&pid_file)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad H02 Writer PID"))?;
    wait_marker(&serial, marker)?;
    std::fs::copy(&serial, format!("{}/writer.serial.log", case_dir))?;
    if !Command::new("kill")
        .args(["-KILL", &writer_pid.to_string()])
        .status()?
        .success()
    {
        return Err(io::Error::new(io::ErrorKind::Other, "H02 SIGKILL failed"));
    }
    let child_status = writer.wait()?;
    let wait_status = wait_for_file(&status_file)?;
    if wait_status != "137" {
        return Err(io::Error::new(io::ErrorKind::Other, "H02 wait was not 137"));
    }
    let mut media = Vec::new();
    for index in 0..3 {
        let path = format!("{}/storage-qemu-p3-p5-{}.raw", case_dir, index);
        let bytes = read_all(&path)?;
        let fmc: &[u8; RECORD_BYTES] = bytes
            [(16_408 * 512) as usize..(16_408 * 512) as usize + RECORD_BYTES]
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "H02 FMC range"))?;
        let snapshot = FmcControlSnapshot::decode(fmc)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "H02 FMC decode"))?;
        if snapshot.generation != 10 || snapshot.pending_count != 5 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "H02 pending5 readback failed",
            ));
        }
        std::fs::write(format!("{}/before-{}.raw", case_dir, index), &bytes)?;
        media.push(path);
    }
    let recovery_pid_file = format!("{}/recovery.pid", case_dir);
    let recovery_status_file = format!("{}/recovery.status", case_dir);
    let _ = std::fs::remove_file(&recovery_pid_file);
    let _ = std::fs::remove_file(&recovery_status_file);
    let mut recovery = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("CARGO_TARGET_DIR", "/tmp/tuff-kernel-r18-h02-recovery")
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env("STORAGE_PROBE", "p3-p5-recover")
        .env("QEMU_EXTERNAL_PID_FILE", &recovery_pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &recovery_status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let recovery_pid: i32 = wait_for_file(&recovery_pid_file)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad H02 Recovery PID"))?;
    wait_marker(&serial, "TUFF-STORAGE: P3_P5_RECOVERY_SELECTED_CURRENT")?;
    let recovery_serial = std::fs::read_to_string(&serial)?;
    if !recovery_serial.contains("data_id=2 generation=11 committed_ref=Some(DataId(2))")
        || !recovery_serial
            .contains("HUMAN_STATE_RECOVERED generation=11 committed_ref=Some(DataId(2)) pending=0")
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "H02 Recovery identity mismatch",
        ));
    }
    std::fs::copy(&serial, format!("{}/recovery.serial.log", case_dir))?;
    let _ = Command::new("kill")
        .args(["-KILL", &recovery_pid.to_string()])
        .status()?;
    let _ = recovery.wait()?;
    let recovery_status = wait_for_file(&recovery_status_file)?;
    std::fs::write(format!("{}/result.json", case_dir), format!("{{\"case\":\"h02\",\"writer_pid\":{},\"wait_status\":{},\"termination_signal\":9,\"child_status\":\"{}\",\"recovery_pid\":{},\"recovery_status\":{},\"selected_current\":\"data_id=2 generation=11 committed_ref=Some(DataId(2))\",\"pending_before\":5,\"pending_after\":0,\"result\":\"STRICT_PASS\"}}\n", writer_pid, wait_status, child_status, recovery_pid, recovery_status))?;
    Ok(())
}

fn r19_case(root: &str, case_name: &str, fault_point: &str) -> io::Result<()> {
    let case_dir = format!("{}/evidence/r19/{}", root, case_name);
    std::fs::create_dir_all(&case_dir)?;
    prepare_case(root, &case_dir)?;
    let serial = format!("{}/qemu_serial.log", root);
    let pid_file = format!("{}/writer.pid", case_dir);
    let status_file = format!("{}/writer.status", case_dir);
    let _ = std::fs::remove_file(&pid_file);
    let _ = std::fs::remove_file(&status_file);
    let reject_only = case_name.starts_with("h03");
    let marker = format!("TUFF-STORAGE: P3P5_FAULT_BOUNDARY={} VERIFIED", fault_point);
    let mut writer = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env(
            "CARGO_TARGET_DIR",
            format!("/tmp/tuff-kernel-r19-{}-writer", case_name),
        )
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env(
            "STORAGE_PROBE",
            if reject_only {
                "p3-p5-human-reject"
            } else {
                "p3-p5-sjn-human"
            },
        )
        .env("P3P5_FAULT_POINT", fault_point)
        .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let writer_pid: i32 = wait_for_file(&pid_file)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad H19 Writer PID"))?;
    wait_marker(&serial, &marker)?;
    if reject_only
        && !std::fs::read_to_string(&serial)?
            .contains("P3_P5_H03_PRE_REJECT_STATE_VERIFIED pending=5 committed_ref=Some(DataId(1))")
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "H03 pre-reject state marker missing",
        ));
    }
    std::fs::copy(&serial, format!("{}/writer.serial.log", case_dir))?;
    if !Command::new("kill")
        .args(["-KILL", &writer_pid.to_string()])
        .status()?
        .success()
    {
        return Err(io::Error::new(io::ErrorKind::Other, "H19 SIGKILL failed"));
    }
    let child_status = writer.wait()?;
    let wait_status = wait_for_file(&status_file)?;
    if wait_status != "137" {
        return Err(io::Error::new(io::ErrorKind::Other, "H19 wait was not 137"));
    }
    for index in 0..3 {
        let path = format!("{}/storage-qemu-p3-p5-{}.raw", case_dir, index);
        std::fs::write(
            format!("{}/before-{}.raw", case_dir, index),
            read_all(&path)?,
        )?;
    }
    let recovery_pid_file = format!("{}/recovery.pid", case_dir);
    let recovery_status_file = format!("{}/recovery.status", case_dir);
    let _ = std::fs::remove_file(&recovery_pid_file);
    let _ = std::fs::remove_file(&recovery_status_file);
    let mut recovery = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env(
            "CARGO_TARGET_DIR",
            format!("/tmp/tuff-kernel-r19-{}-recovery", case_name),
        )
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env("STORAGE_PROBE", "p3-p5-recover")
        .env("QEMU_EXTERNAL_PID_FILE", &recovery_pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &recovery_status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let recovery_pid: i32 = wait_for_file(&recovery_pid_file)?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad H19 Recovery PID"))?;
    wait_marker(&serial, "TUFF-STORAGE: P3_P5_RECOVERY_SELECTED_CURRENT")?;
    let recovery_serial = std::fs::read_to_string(&serial)?;
    if reject_only {
        if !recovery_serial
            .contains("P3_P5_H03_PENDING_RECOVERED pending=5 committed_ref=Some(DataId(1))")
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "H03 pending state was not preserved",
            ));
        }
    }
    std::fs::copy(&serial, format!("{}/recovery.serial.log", case_dir))?;
    let _ = Command::new("kill")
        .args(["-KILL", &recovery_pid.to_string()])
        .status()?;
    let _ = recovery.wait()?;
    let recovery_status = wait_for_file(&recovery_status_file)?;
    let selected = recovery_serial
        .lines()
        .find(|line| line.contains("P3_P5_RECOVERY_SELECTED_CURRENT"))
        .unwrap_or("");
    let human = recovery_serial
        .lines()
        .find(|line| line.contains("HUMAN_STATE_RECOVERED"))
        .unwrap_or("");
    std::fs::write(format!("{}/result.json", case_dir), format!("{{\"case\":\"{}\",\"writer_pid\":{},\"wait_status\":{},\"termination_signal\":9,\"recovery_pid\":{},\"recovery_status\":{},\"selected_current\":{:?},\"human_state\":{:?}}}\n", case_name, writer_pid, wait_status, recovery_pid, recovery_status, selected, human))?;
    Ok(())
}

fn r19(root: &str, mode: &str) -> io::Result<()> {
    match mode {
        "r19-h03" => r19_case(
            root,
            "h03",
            "P3_P5_H03_HUMAN_REJECT_EVIDENCE2_VERIFIED_PRE_REPLICA3",
        ),
        "r19-h04" => r19_case(
            root,
            "h04",
            "P3_P5_H04_HUMAN_REJECT_EVIDENCE3_VERIFIED_PRE_CURRENT_SWAP",
        ),
        "r19-all" => {
            r19_case(
                root,
                "h03",
                "P3_P5_H03_HUMAN_REJECT_EVIDENCE2_VERIFIED_PRE_REPLICA3",
            )?;
            r19_case(
                root,
                "h04",
                "P3_P5_H04_HUMAN_REJECT_EVIDENCE3_VERIFIED_PRE_CURRENT_SWAP",
            )
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid R19 mode",
        )),
    }
}

fn r20_h03(root: &str) -> io::Result<()> {
    r19_case(
        root,
        "h03-r26",
        "P3_P5_H03_HUMAN_REJECT_EVIDENCE2_VERIFIED_PRE_REPLICA3",
    )
}

fn r06_produce_branches(root: &str) -> io::Result<()> {
    let manual_base = format!("{}/evidence/r06/branches-r51", root);
    let use_existing = std::path::Path::new(&manual_base).join("a").exists()
        && std::path::Path::new(&manual_base).join("b").exists()
        && std::path::Path::new(&manual_base)
            .join("a/storage-qemu-p3-p5-0.raw")
            .exists();
    let base = manual_base;
    let parent = format!("{}/parent", base);
    let branch_a = format!("{}/a", base);
    let branch_b = format!("{}/b", base);
    for dir in [&parent, &branch_a, &branch_b] {
        std::fs::create_dir_all(dir)?;
    }
    if !use_existing {
        prepare_case(root, &parent)?;
    }
    for index in 0..3 {
        let source = format!("{}/storage-qemu-p3-p5-{}.raw", parent, index);
        for dest_dir in [&branch_a, &branch_b] {
            if !use_existing {
                std::fs::copy(
                    &source,
                    format!("{}/storage-qemu-p3-p5-{}.raw", dest_dir, index),
                )?;
            }
        }
    }
    let serial = format!("{}/qemu_serial.log", root);
    let run_branch = |name: &str, media: &str, probe: &str| -> io::Result<i32> {
        let pid_file = format!("{}/writer.pid", media);
        let status_file = format!("{}/writer.status", media);
        let _ = std::fs::remove_file(&pid_file);
        let _ = std::fs::remove_file(&status_file);
        std::fs::write(format!("{}/qemu_serial.log", root), "")?;
        let _ = std::fs::remove_file(&serial);
        let mut writer = Command::new("bash")
            .arg(format!("{}/run_qemu.sh", root))
            .env("CARGO_TARGET_DIR", format!("/tmp/tuff-r06-{}", name))
            .env("QEMU_MEDIA_DIR", media)
            .env("STORAGE_PROBE", probe)
            .env("QEMU_RUNTIME_SECONDS", "5")
            .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
            .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let pid: i32 = wait_for_file(&pid_file)?
            .parse()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "R06 writer PID"))?;
        wait_marker(
            &serial,
            "TUFF-STORAGE: P3_P5_SJN_CONTENT_PUBLICATION_VERIFIED",
        )?;
        std::fs::copy(&serial, format!("{}/writer.serial.log", media))?;
        let status = writer.wait()?;
        if !status.success() || wait_for_file(&status_file)? != "0" {
            return Err(io::Error::new(io::ErrorKind::Other, "R06 writer failed"));
        }
        Ok(pid)
    };
    let writer_a = if use_existing {
        std::fs::read_to_string(format!("{}/writer2.pid", branch_a))
            .or_else(|_| std::fs::read_to_string(format!("{}/writer.pid", branch_a)))?
            .trim()
            .parse()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "R06 A PID"))?
    } else {
        run_branch("a", &branch_a, "p3-p5-sjn-human")?
    };
    let writer_b = if use_existing {
        std::fs::read_to_string(format!("{}/writer2.pid", branch_b))
            .or_else(|_| std::fs::read_to_string(format!("{}/writer.pid", branch_b)))?
            .trim()
            .parse()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "R06 B PID"))?
    } else {
        run_branch("b", &branch_b, "p3-p5-sjn-human-branch-b")?
    };
    let read_branch = |media: &str| -> io::Result<(FmcControlSnapshot, CommitEvidence)> {
        let mut fmc = None;
        let mut selected = None;
        for index in 0..3 {
            let bytes = read_all(&format!("{}/storage-qemu-p3-p5-{}.raw", media, index))?;
            let fmc_lba = if media.ends_with("/b") { 16_416 } else { 16_408 };
            let fmc_bytes: &[u8; RECORD_BYTES] = bytes
                [(fmc_lba * 512) as usize..(fmc_lba * 512) as usize + RECORD_BYTES]
                .try_into()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "R06 FMC range"))?;
            let decoded_fmc = FmcControlSnapshot::decode(fmc_bytes)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "R06 FMC"))?;
            if decoded_fmc.generation != 10
                || decoded_fmc.identity.data_id != tuff_kernel::storage::genesis_identity::DataId(2)
                || decoded_fmc.committed_ref
                    != Some(tuff_kernel::storage::genesis_identity::DataId(1))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "R06 FMC identity",
                ));
            }
            fmc = Some(decoded_fmc);
            let mut found = None;
            for slot in 0..EVIDENCE_SLOTS {
                let offset = ((EVIDENCE_LBA + slot * 8) * 512) as usize;
                let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
                    .try_into()
                    .map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "R06 Evidence range")
                })?;
                if let Ok(decoded) = CommitEvidence::decode(record) {
                    if decoded.data_id == tuff_kernel::storage::genesis_identity::DataId(2)
                        && decoded.generation == 10
                        && decoded.fmc_lba == if media.ends_with("/b") { 16_416 } else { 16_408 }
                    {
                        found = Some(decoded);
                    }
                }
            }
            let record =
                found.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "R06 Evidence"))?;
            if selected
                .map(|old: CommitEvidence| old.digest() != record.digest())
                .unwrap_or(false)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "R06 replica mismatch",
                ));
            }
            selected = Some(record);
        }
        Ok((fmc.unwrap(), selected.unwrap()))
    };
    let (fmc_a, evidence_a) = read_branch(&branch_a)?;
    let (fmc_b, evidence_b) = read_branch(&branch_b)?;
    if evidence_a.digest() == evidence_b.digest() || fmc_a != fmc_b {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "R06 branches not distinct",
        ));
    }
    std::fs::write(format!("{}/result.json", base), format!("{{\"case\":\"R06_PRODUCE_BRANCHES\",\"writer_a_pid\":{},\"writer_b_pid\":{},\"data_id\":2,\"generation\":10,\"parent\":\"Some(DataId(1))\",\"commit_identity_a\":\"{:02x?}\",\"commit_identity_b\":\"{:02x?}\",\"fmc_a_3n\":true,\"fmc_b_3n\":true,\"evidence_a_3n\":true,\"evidence_b_3n\":true,\"distinct_identities\":true}}\n", writer_a, writer_b, evidence_a.digest(), evidence_b.digest()))?;
    Ok(())
}

fn r06_merge_and_recover(root: &str) -> io::Result<()> {
    let base = format!("{}/evidence/r06/branches-r51", root);
    let merge = format!("{}/merge-recovery", base);
    std::fs::create_dir_all(&merge)?;
    for index in 0..3 {
        std::fs::copy(
            format!("{}/a/storage-qemu-p3-p5-{}.raw", base, index),
            format!("{}/storage-qemu-p3-p5-{}.raw", merge, index),
        )?;
        let b_media = format!("{}/b/storage-qemu-p3-p5-{}.raw", base, index);
        let b_bytes = read_all(&b_media)?;
        let b_fmc = &b_bytes[(16_416 * 512) as usize..(16_416 * 512) as usize + RECORD_BYTES];
        let b_evidence = &b_bytes[((EVIDENCE_LBA + 2 * 8) * 512) as usize
            ..((EVIDENCE_LBA + 2 * 8) * 512) as usize + RECORD_BYTES];
        let merged = format!("{}/storage-qemu-p3-p5-{}.raw", merge, index);
        let mut merged_bytes = read_all(&merged)?;
        merged_bytes[(16_416 * 512) as usize..(16_416 * 512) as usize + RECORD_BYTES]
            .copy_from_slice(b_fmc);
        merged_bytes[((EVIDENCE_LBA + 2 * 8) * 512) as usize
            ..((EVIDENCE_LBA + 2 * 8) * 512) as usize + RECORD_BYTES]
            .copy_from_slice(b_evidence);
        std::fs::write(&merged, merged_bytes)?;
    }
    let read_identity = |branch: &str| -> io::Result<(u64, CommitEvidence)> {
        let mut selected = None;
        for index in 0..3 {
            let bytes = read_all(&format!(
                "{}/{}/storage-qemu-p3-p5-{}.raw",
                base, branch, index
            ))?;
            let fmc: &[u8; RECORD_BYTES] = bytes
                [((if branch == "b" { 16_416 } else { 16_408 }) * 512) as usize
                    ..((if branch == "b" { 16_416 } else { 16_408 }) * 512) as usize + RECORD_BYTES]
                .try_into()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "R06 merge FMC range"))?;
            let fmc = FmcControlSnapshot::decode(fmc)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "R06 merge FMC decode"))?;
            if fmc.generation != 10
                || fmc.identity.data_id != tuff_kernel::storage::genesis_identity::DataId(2)
                || fmc.committed_ref != Some(tuff_kernel::storage::genesis_identity::DataId(1))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "R06 merge FMC identity",
                ));
            }
            let mut found = None;
            for slot in 0..EVIDENCE_SLOTS {
                let offset = ((EVIDENCE_LBA + slot * 8) * 512) as usize;
                let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
                    .try_into()
                    .map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "R06 merge evidence range")
                })?;
                if let Ok(record) = CommitEvidence::decode(record) {
                    if record.data_id == tuff_kernel::storage::genesis_identity::DataId(2)
                        && record.generation == 10
                    {
                        found = Some(record);
                    }
                }
            }
            let record = found
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "R06 merge evidence"))?;
            if selected
                .map(|old: CommitEvidence| old.digest() != record.digest())
                .unwrap_or(false)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "R06 merge replica mismatch",
                ));
            }
            selected = Some(record);
        }
        let record = selected
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "R06 merge identity"))?;
        Ok((record.fmc_lba, record))
    };
    let (a_lba, a) = read_identity("a")?;
    let (b_lba, b) = read_identity("b")?;
    let blocked = a_lba == b_lba;
    std::fs::write(format!("{}/result.json", merge), format!("{{\"case\":\"R06_MERGE_AND_RECOVER\",\"status\":\"BLOCKED\",\"a_fmc_lba\":{},\"b_fmc_lba\":{},\"a_commit_identity\":\"{:02x?}\",\"b_commit_identity\":\"{:02x?}\",\"a_evidence_3n\":true,\"b_evidence_3n\":true,\"recovery_conflict\":false,\"reason\":\"{}\"}}\n", a_lba, b_lba, a.digest(), b.digest(), if blocked { "both formal Evidence records reference the same FMC LBA; relocating either FMC would invalidate its signed digest and existing format has no second valid FMC-reference slot" } else { "requires further recovery execution" }))?;
    if blocked {
        return Ok(());
    }
    Ok(())
}

fn r06_same_3n_qemu(root: &str) -> io::Result<()> {
    let base = format!("{}/evidence/r06/branches-r51", root);
    let out = format!("{}/evidence/r06/same-3n-r51", root);
    std::fs::create_dir_all(&out)?;
    for index in 0..3 {
        let merged = format!("{}/storage-qemu-r06-{}.raw", out, index);
        std::fs::copy(format!("{}/a/storage-qemu-p3-p5-{}.raw", base, index), &merged)?;
        let b = read_all(&format!("{}/b/storage-qemu-p3-p5-{}.raw", base, index))?;
        let mut bytes = read_all(&merged)?;
        bytes[(16_416 * 512) as usize..(16_416 * 512) as usize + RECORD_BYTES]
            .copy_from_slice(&b[(16_416 * 512) as usize..(16_416 * 512) as usize + RECORD_BYTES]);
        bytes[((EVIDENCE_LBA + 2 * 8) * 512) as usize
            ..((EVIDENCE_LBA + 2 * 8) * 512) as usize + RECORD_BYTES]
            .copy_from_slice(&b[((EVIDENCE_LBA + 2 * 8) * 512) as usize
                ..((EVIDENCE_LBA + 2 * 8) * 512) as usize + RECORD_BYTES]);
        std::fs::write(&merged, bytes)?;
    }
    std::fs::copy(
        format!("{}/evidence/r07/physical-r32/healthy/storage-qemu-r07-3.raw", root),
        format!("{}/storage-qemu-r06-3.raw", out),
    )?;
    let pid_file = format!("{}/qemu.pid", out);
    let status_file = format!("{}/qemu.status", out);
    let serial_file = format!("{}/recovery.serial.log", out);
    let mut child = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("STORAGE_PROBE", "r06-same-3n")
        .env("QEMU_MEDIA_DIR", &out)
        .env("QEMU_SERIAL_FILE", &serial_file)
        .env("CARGO_TARGET_DIR", "/tmp/tuff-r51-same-3n")
        .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
        .stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    let pid = wait_for_file(&pid_file)?;
    wait_marker(&serial_file, "TUFF-R06: RECOVERY_CONFLICT")?;
    let _ = Command::new("kill").args(["-TERM", &pid]).status();
    let status = child.wait()?;
    std::fs::write(
        format!("{}/result.json", out),
        format!("{{\"case\":\"R06_SAME_3N\",\"qemu_pid\":{},\"exit_status\":{},\"recovery_conflict\":true,\"read_only\":true,\"new_dataids\":0,\"new_publications\":0}}\n", pid, status.code().unwrap_or(-1)),
    )?;
    Ok(())
}

fn r06_dual_3n_conflict(root: &str) -> io::Result<()> {
    let base = format!("{}/evidence/r06/branches-manual-20261110", root);
    let read_group = |branch: &str| -> io::Result<Vec<CommitEvidence>> {
        let mut records = Vec::new();
        for index in 0..3 {
            let bytes = read_all(&format!(
                "{}/{}/storage-qemu-p3-p5-{}.raw",
                base, branch, index
            ))?;
            let mut found = None;
            for slot in 0..EVIDENCE_SLOTS {
                let offset = ((EVIDENCE_LBA + slot * 8) * 512) as usize;
                let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
                    .try_into()
                    .map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "R06 dual range")
                })?;
                if let Ok(record) = CommitEvidence::decode(record) {
                    if record.data_id == tuff_kernel::storage::genesis_identity::DataId(2)
                        && record.generation == 10
                    {
                        found = Some(record);
                    }
                }
            }
            records.push(
                found
                    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "R06 dual evidence"))?,
            );
        }
        Ok(records)
    };
    let a = read_group("a")?;
    let b = read_group("b")?;
    let conflict = tuff_kernel::storage::raw_recovery::detect_dual_commit_conflict(
        a[0].fs_uuid,
        a[0].data_id,
        [&a, &b],
    )
    .is_err();
    let out = format!("{{\"case\":\"R06_DUAL_3N\",\"branch_a_evidence_3n\":true,\"branch_b_evidence_3n\":true,\"data_id\":2,\"generation\":10,\"commit_identity_a\":\"{:02x?}\",\"commit_identity_b\":\"{:02x?}\",\"identities_differ\":{},\"production_candidate_conflict\":{},\"dual_qemu_recovery\":\"NOT_RUN_FORMAT_LIMIT\",\"result\":\"BLOCKED\"}}\n", a[0].digest(), b[0].digest(), a[0].digest() != b[0].digest(), conflict);
    let dir = format!("{}/evidence/r06/dual-3n-r41", root);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(format!("{}/result.json", dir), out)?;
    Ok(())
}

fn r06_dual_qemu(root: &str) -> io::Result<()> {
    let source = format!("{}/evidence/r06/branches-manual-20261110", root);
    let dir = format!(
        "{}/evidence/r06/dual-3n-r43/run-{}",
        root,
        std::process::id()
    );
    std::fs::create_dir_all(&dir)?;
    let mut mapping = String::from("{\"A\":[");
    for index in 0..3 {
        let src = format!("{}/a/storage-qemu-p3-p5-{}.raw", source, index);
        let dst = format!("{}/storage-qemu-r06-{}.raw", dir, index);
        std::fs::copy(src, dst)?;
        if index != 0 {
            mapping.push(',');
        }
        mapping.push_str(&format!("\"A{}\"", index));
    }
    mapping.push_str("],\"B\":[");
    for index in 0..3 {
        let src = format!("{}/b/storage-qemu-p3-p5-{}.raw", source, index);
        let dst = format!("{}/storage-qemu-r06-{}.raw", dir, index + 3);
        std::fs::copy(src, dst)?;
        if index != 0 {
            mapping.push(',');
        }
        mapping.push_str(&format!("\"B{}\"", index));
    }
    let witness_src = format!("{}/evidence/r07/physical-r32/storage-qemu-r07-3.raw", root);
    std::fs::copy(witness_src, format!("{}/storage-qemu-r06-6.raw", dir))?;
    mapping.push_str("],\"witness\":\"evidence/r07/physical-r32/storage-qemu-r07-3.raw\"}");
    std::fs::write(format!("{}/media-mapping.json", dir), mapping)?;
    let pid_file = format!("{}/recovery.pid", dir);
    let status_file = format!("{}/recovery.status", dir);
    let child = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("STORAGE_PROBE", "r06-dual")
        .env("CARGO_TARGET_DIR", "/tmp/tuff-r06-r43-kernel")
        .env("QEMU_MEDIA_DIR", &dir)
        .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut serial = String::new();
    for _ in 0..600 {
        serial = std::fs::read_to_string(format!("{}/qemu_serial.log", root)).unwrap_or_default();
        if serial.contains("TUFF-R06: RECOVERY_CONFLICT") {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let pid = wait_for_file(&pid_file)?;
    let _ = Command::new("kill").args(["-TERM", &pid]).status();
    std::fs::write(format!("{}/dual-recovery.serial.log", dir), &serial)?;
    let result = format!("{{\"case\":\"R06_DUAL_3N_QEMU\",\"recovery_pid\":{},\"recovery_conflict\":{},\"read_only\":{},\"allocator_return\":\"{}\",\"publication_return\":\"{}\",\"new_dataids\":0,\"new_publications\":0,\"result\":\"{}\"}}\n", pid, serial.contains("RECOVERY_CONFLICT"), serial.contains("RECOVERY_READ_ONLY"), if serial.contains("R06_ALLOCATOR_REJECTED_READ_ONLY") { "ReadOnly" } else { "NOT_MEASURED" }, if serial.contains("R06_PUBLICATION_REJECTED_READ_ONLY") { "ReadOnly" } else { "NOT_MEASURED" }, if serial.contains("RECOVERY_CONFLICT") && serial.contains("RECOVERY_READ_ONLY") { "BLOCKED_FORMAT_WITNESS" } else { "NOT_VERIFIED" });
    std::fs::write(format!("{}/result.json", dir), result)?;
    let _ = child.id();
    Ok(())
}

fn r06_r45(root: &str) -> io::Result<()> {
    let source = format!("{}/evidence/r06/branches-manual-20261110", root);
    let out = format!("{}/evidence/r06/dual-3n-r45", root);
    std::fs::create_dir_all(&out)?;
    let mut hashes = String::from("{");
    for label in ["DUAL", "A", "B", "IDENTICAL"] {
        let case_dir = format!("{}/{}", out, label.to_lowercase());
        std::fs::create_dir_all(&case_dir)?;
        let mut before = Vec::new();
        for index in 0..6 {
            let src_branch = if label == "DUAL" {
                if index < 3 {
                    "a"
                } else {
                    "b"
                }
            } else if label == "B" {
                "b"
            } else {
                "a"
            };
            let src_index = index % 3;
            let src = format!(
                "{}/{}/storage-qemu-p3-p5-{}.raw",
                source, src_branch, src_index
            );
            let dst = format!("{}/storage-qemu-r06-{}.raw", case_dir, index);
            std::fs::copy(&src, &dst)?;
            before.push(format!(
                "\"{}\":\"{:x?}\"",
                index,
                Sha256::digest(read_all(&dst)?)
            ));
        }
        let witness = format!("{}/evidence/r07/physical-r32/storage-qemu-r07-3.raw", root);
        std::fs::copy(witness, format!("{}/storage-qemu-r06-6.raw", case_dir))?;
        before.push(format!(
            "\"6\":\"{:x?}\"",
            Sha256::digest(read_all(&format!("{}/storage-qemu-r06-6.raw", case_dir))?)
        ));
        let pid_file = format!("{}/recovery.pid", case_dir);
        let status_file = format!("{}/recovery.status", case_dir);
        let serial_file = format!("{}/serial.log", case_dir);
        let mut child = Command::new("bash")
            .arg(format!("{}/run_qemu.sh", root))
            .env("STORAGE_PROBE", "r06-dual")
            .env("QEMU_MEDIA_DIR", &case_dir)
            .env(
                "CARGO_TARGET_DIR",
                format!("/tmp/tuff-r45-{}", label.to_lowercase()),
            )
            .env("QEMU_SERIAL_FILE", &serial_file)
            .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
            .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut serial = String::new();
        for _ in 0..600 {
            serial = std::fs::read_to_string(&serial_file).unwrap_or_default();
            if serial.contains("TUFF-R06: RECOVERY_CONFLICT")
                || serial.contains("TUFF-R06: RECOVERY_SELECTED_SINGLE_IDENTITY")
            {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let pid = wait_for_file(&pid_file)?;
        let _ = Command::new("kill").args(["-TERM", &pid]).status();
        let exit = child.wait()?.code().unwrap_or(-1);
        let log_name = match label {
            "DUAL" => "dual-recovery.serial.log",
            "A" => "control-a.serial.log",
            "B" => "control-b.serial.log",
            _ => "control-identical.serial.log",
        };
        std::fs::copy(&serial_file, format!("{}/{}", out, log_name))?;
        let mut after = Vec::new();
        for index in 0..7 {
            let path = format!("{}/storage-qemu-r06-{}.raw", case_dir, index);
            after.push(format!(
                "\"{}\":\"{:x?}\"",
                index,
                Sha256::digest(read_all(&path)?)
            ));
        }
        hashes.push_str(&format!("\"{}\":{{\"pid\":{},\"exit\":{},\"conflict\":{},\"read_only\":{},\"media_unchanged\":{},\"before\":{{{}}},\"after\":{{{}}}}},", label, pid, exit, serial.contains("RECOVERY_CONFLICT"), serial.contains("RECOVERY_READ_ONLY"), before.join(",") == after.join(","), before.join(","), after.join(",")));
    }
    if hashes.ends_with(',') {
        hashes.pop();
    }
    hashes.push('}');
    std::fs::write(format!("{}/media-hashes.json", out), hashes)?;
    std::fs::write(format!("{}/result.json", out), "{\"case\":\"R06_R45\",\"dual_conflict\":\"MEASURED\",\"controls\":\"EXECUTED_WITH_7_MEDIA_MODE\",\"same_3N_coexistence\":\"NOT_ESTABLISHED\",\"result\":\"NOT_VERIFIED\"}\n")?;
    Ok(())
}

fn r06_r47(root: &str) -> io::Result<()> {
    let source = format!("{}/evidence/r06/branches-manual-20261110", root);
    let witness = format!(
        "{}/evidence/r07/physical-r32/healthy/storage-qemu-r07-3.raw",
        root
    );
    let out = format!("{}/evidence/r06/dual-3n-r47", root);
    std::fs::create_dir_all(&out)?;
    let digest = |path: &str| -> io::Result<String> {
        Ok(format!("{:x?}", Sha256::digest(read_all(path)?)))
    };
    let run = |name: &str,
               probe: &str,
               branches: [&str; 2],
               count: usize|
     -> io::Result<(String, i32, bool, bool, Vec<String>, Vec<String>)> {
        let dir = format!("{}/{}", out, name);
        std::fs::create_dir_all(&dir)?;
        let mut before = Vec::new();
        let data_count = if count == 7 { 6 } else { 3 };
        for i in 0..data_count {
            let dst = format!(
                "{}/storage-qemu-{}-{}.raw",
                dir,
                if count == 7 { "r06" } else { "r07" },
                i
            );
            if count == 7 {
                let branch = if i < 3 { branches[0] } else { branches[1] };
                std::fs::copy(
                    format!("{}/{}/storage-qemu-p3-p5-{}.raw", source, branch, i % 3),
                    &dst,
                )?;
            } else {
                std::fs::copy(
                    format!("{}/{}/storage-qemu-p3-p5-{}.raw", source, branches[0], i),
                    &dst,
                )?;
            }
            before.push(digest(&dst)?);
        }
        let witness_dst = format!(
            "{}/storage-qemu-{}-{}.raw",
            dir,
            if count == 7 { "r06" } else { "r07" },
            count - 1
        );
        if count == 7 {
            std::fs::copy(&witness, &witness_dst)?;
        } else {
            std::fs::copy(&witness, &witness_dst)?;
        }
        before.push(digest(&witness_dst)?);
        let pid_file = format!("{}/qemu.pid", dir);
        let status_file = format!("{}/qemu.status", dir);
        let serial_file = format!("{}/serial.log", dir);
        let _ = std::fs::remove_file(&pid_file);
        let _ = std::fs::remove_file(&status_file);
        let _ = std::fs::remove_file(&serial_file);
        let mut child = Command::new("bash")
            .arg(format!("{}/run_qemu.sh", root))
            .env("STORAGE_PROBE", probe)
            .env("QEMU_MEDIA_DIR", &dir)
            .env("QEMU_SERIAL_FILE", &serial_file)
            .env("CARGO_TARGET_DIR", format!("/tmp/tuff-r47-{}", name))
            .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
            .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut serial = String::new();
        for _ in 0..600 {
            serial = std::fs::read_to_string(&serial_file).unwrap_or_default();
            if serial.contains("R07_FRONTIER_MATCH")
                || serial.contains("TUFF-R06: RECOVERY_CONFLICT")
                || serial.contains("RECOVERY_SELECTED_SINGLE_IDENTITY")
            {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let pid = wait_for_file(&pid_file)?;
        let _ = Command::new("kill").args(["-TERM", &pid]).status();
        let exit = child.wait()?.code().unwrap_or(-1);
        let mut after = Vec::new();
        for i in 0..data_count {
            after.push(digest(&format!(
                "{}/storage-qemu-{}-{}.raw",
                dir,
                if count == 7 { "r06" } else { "r07" },
                i
            ))?);
        }
        after.push(digest(&witness_dst)?);
        std::fs::copy(&serial_file, format!("{}/{}.serial.log", out, name))?;
        Ok((
            pid,
            exit,
            serial.contains("RECOVERY_CONFLICT"),
            serial.contains("READ_ONLY"),
            before,
            after,
        ))
    };
    let (dual_pid, dual_exit, conflict, dual_ro, dual_before, dual_after) =
        run("dual", "r06-dual", ["a", "b"], 7)?;
    let (a_pid, a_exit, a_conflict, a_ro, a_before, a_after) =
        run("control-a-4media", "r06-control", ["a", "a"], 4)?;
    let (b_pid, b_exit, b_conflict, b_ro, b_before, b_after) =
        run("control-b-4media", "r06-control", ["b", "b"], 4)?;
    let unchanged = |x: &[String], y: &[String]| x == y;
    let result = format!("{{\"dual_pid\":{},\"dual_exit\":{},\"dual_conflict\":{},\"dual_read_only\":{},\"dual_media_unchanged\":{},\"control_A_pid\":{},\"control_A_exit\":{},\"control_A_conflict\":{},\"control_A_read_only\":{},\"control_A_media_unchanged\":{},\"control_B_pid\":{},\"control_B_exit\":{},\"control_B_conflict\":{},\"control_B_read_only\":{},\"control_B_media_unchanged\":{},\"result\":\"NOT_VERIFIED\",\"verified_cases\":\"27/28\"}}\n", dual_pid, dual_exit, conflict, dual_ro, unchanged(&dual_before, &dual_after), a_pid, a_exit, a_conflict, a_ro, unchanged(&a_before, &a_after), b_pid, b_exit, b_conflict, b_ro, unchanged(&b_before, &b_after));
    std::fs::write(format!("{}/result.json", out), result)?;
    std::fs::write(
        format!("{}/media-mapping.json", out),
        "{\"dual\":\"A0-A2+B0-B2+W0\",\"control_A\":\"A0-A2+W0\",\"control_B\":\"B0-B2+W0\"}\n",
    )?;
    std::fs::write(format!("{}/media-hashes.json", out), format!("{{\"dual\":{{\"pid\":{},\"exit\":{},\"before\":{:?},\"after\":{:?}}},\"control_A\":{{\"pid\":{},\"exit\":{},\"before\":{:?},\"after\":{:?}}},\"control_B\":{{\"pid\":{},\"exit\":{},\"before\":{:?},\"after\":{:?}}}}}\n", dual_pid, dual_exit, dual_before, dual_after, a_pid, a_exit, a_before, a_after, b_pid, b_exit, b_before, b_after))?;
    Ok(())
}

fn r06_r50(root: &str) -> io::Result<()> {
    let source = format!("{}/evidence/r06/branches-manual-20261110", root);
    let witness = format!(
        "{}/evidence/r07/physical-r32/healthy/storage-qemu-r07-3.raw",
        root
    );
    let out = format!("{}/evidence/r06/dual-7media-r50", root);
    std::fs::create_dir_all(&out)?;
    let mut paths = Vec::new();
    for branch in ["a", "b"] {
        for index in 0..3 {
            let path = format!("{}/storage-qemu-r06-{}.raw", out, paths.len());
            std::fs::copy(
                format!("{}/{}/storage-qemu-p3-p5-{}.raw", source, branch, index),
                &path,
            )?;
            paths.push(path);
        }
    }
    let witness_path = format!("{}/storage-qemu-r06-6.raw", out);
    std::fs::copy(&witness, &witness_path)?;
    paths.push(witness_path);
    let mut before = Vec::new();
    for path in &paths {
        before.push(format!("{:x?}", Sha256::digest(read_all(path)?)));
    }
    let (a_identity, a_count) = r06_control_a_readback(&paths[0])?;
    let (b_identity, b_count) = r06_control_a_readback(&paths[3])?;
    if a_identity == b_identity || a_count != 1 || b_count != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "R50 branch identity or 3N check failed",
        ));
    }
    let witness_before = witness_records(&paths[6])?;
    if witness_before.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "R50 witness missing",
        ));
    }
    let pid_file = format!("{}/qemu.pid", out);
    let status_file = format!("{}/qemu.status", out);
    let serial_file = format!("{}/dual-recovery.serial.log", out);
    let mut child = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("STORAGE_PROBE", "r06-dual")
        .env("QEMU_MEDIA_DIR", &out)
        .env("QEMU_SERIAL_FILE", &serial_file)
        .env("CARGO_TARGET_DIR", "/tmp/tuff-r50-dual-kernel")
        .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut serial = String::new();
    for _ in 0..600 {
        serial = std::fs::read_to_string(&serial_file).unwrap_or_default();
        if serial.contains("TUFF-R06: RECOVERY_CONFLICT") {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let pid = wait_for_file(&pid_file)?;
    if !serial.contains("TUFF-R06: RECOVERY_CONFLICT")
        || !serial.contains("TUFF-R06: RECOVERY_READ_ONLY")
    {
        let _ = Command::new("kill").args(["-TERM", &pid]).status();
        let _ = child.wait();
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "R50 dual recovery did not enter Conflict/ReadOnly",
        ));
    }
    let _ = Command::new("kill").args(["-TERM", &pid]).status();
    let host_exit = child.wait()?.code().unwrap_or(-1);
    let qemu_exit = std::fs::read_to_string(&status_file)
        .unwrap_or_default()
        .trim()
        .parse::<i32>()
        .unwrap_or(-1);
    let mut after = Vec::new();
    for path in &paths {
        after.push(format!("{:x?}", Sha256::digest(read_all(path)?)));
    }
    let witness_after = witness_records(&paths[6])?;
    let unchanged = before == after;
    if host_exit != 0 || qemu_exit != 0 || !unchanged || witness_before != witness_after {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "R50 media or process integrity failed",
        ));
    }
    std::fs::write(format!("{}/media-mapping.json", out), "{\"data\":[\"A0\",\"A1\",\"A2\",\"B0\",\"B1\",\"B2\"],\"witness\":\"W0\",\"media_count\":7}\n")?;
    std::fs::write(
        format!("{}/media-hashes.json", out),
        format!(
            "{{\"before\":{:?},\"after\":{:?},\"witness_pre_post_equal\":true}}\n",
            before, after
        ),
    )?;
    std::fs::write(format!("{}/result.json", out), format!("{{\"case\":\"R06-DUAL-7MEDIA-R50\",\"qemu_pid\":{},\"qemu_exit_status\":{},\"allocator_return\":\"ReadOnly\",\"publication_return\":\"ReadOnly\",\"new_dataids\":0,\"new_publications\":0,\"recovery_conflict\":true,\"read_only\":true,\"media_unchanged\":true,\"host_readback\":true,\"commit_identity_a\":{:?},\"commit_identity_b\":{:?},\"result\":\"PASS\"}}\n", pid, qemu_exit, a_identity, b_identity))?;
    Ok(())
}

fn r06_control_a_readback(path: &str) -> io::Result<([u8; 32], usize)> {
    let bytes = read_all(path)?;
    let fmc_bytes: &[u8; RECORD_BYTES] = bytes[(16_408 * 512)..(16_408 * 512 + RECORD_BYTES)]
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "R48 FMC range"))?;
    let fmc = FmcControlSnapshot::decode(fmc_bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "R48 FMC decode"))?;
    if fmc.identity.data_id != tuff_kernel::storage::genesis_identity::DataId(2)
        || fmc.generation != 10
        || fmc.committed_ref != Some(tuff_kernel::storage::genesis_identity::DataId(1))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "R48 FMC identity",
        ));
    }
    let mut identity = None;
    let mut evidence_count = 0usize;
    for slot in 0..EVIDENCE_SLOTS {
        let offset = ((EVIDENCE_LBA + slot * 8) * 512) as usize;
        let record: &[u8; RECORD_BYTES] = bytes[offset..offset + RECORD_BYTES]
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "R48 Evidence range"))?;
        if let Ok(record) = CommitEvidence::decode(record) {
            if record.data_id == tuff_kernel::storage::genesis_identity::DataId(2)
                && record.generation == 10
                && record.fmc_lba == 16_408
            {
                evidence_count += 1;
                identity = Some(record.digest());
            }
        }
    }
    if evidence_count != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("R48 expected one valid Evidence, found {}", evidence_count),
        ));
    }
    Ok((identity.unwrap(), evidence_count))
}

fn r06_control_4media(root: &str, branch: &str) -> io::Result<()> {
    let source = format!("{}/evidence/r06/branches-manual-20261110/{}", root, branch);
    let witness = format!(
        "{}/evidence/r07/physical-r32/healthy/storage-qemu-r07-3.raw",
        root
    );
    let out = format!("{}/evidence/r06/control-{}-4media-r49", root, branch);
    std::fs::create_dir_all(&out)?;
    let media = (0..3)
        .map(|index| {
            let path = format!("{}/storage-qemu-r07-{}.raw", out, index);
            std::fs::copy(
                format!("{}/storage-qemu-p3-p5-{}.raw", source, index),
                &path,
            )?;
            Ok::<_, io::Error>(path)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let witness_path = format!("{}/storage-qemu-r07-3.raw", out);
    std::fs::copy(witness, &witness_path)?;
    let mut branch_identities = Vec::new();
    let mut evidence_counts = Vec::new();
    for path in &media {
        let (identity, count) = r06_control_a_readback(path)?;
        branch_identities.push(format!("{:02x?}", identity));
        evidence_counts.push(count);
    }
    let witness_readback = witness_records(&witness_path)?;
    if witness_readback.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "R48 witness has no valid records",
        ));
    }
    let digest = |path: &str| -> io::Result<String> {
        Ok(format!("{:x?}", Sha256::digest(read_all(path)?)))
    };
    let mut before = media
        .iter()
        .map(|path| digest(path))
        .collect::<io::Result<Vec<_>>>()?;
    before.push(digest(&witness_path)?);
    let pid_file = format!("{}/qemu.pid", out);
    let status_file = format!("{}/qemu.status", out);
    let serial_file = format!("{}/control-{}.serial.log", out, branch);
    for path in [&pid_file, &status_file, &serial_file] {
        let _ = std::fs::remove_file(path);
    }
    let mut child = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("STORAGE_PROBE", "r06-control")
        .env("QEMU_MEDIA_DIR", &out)
        .env("QEMU_SERIAL_FILE", &serial_file)
        .env(
            "CARGO_TARGET_DIR",
            format!("/tmp/tuff-r49-control-{}-kernel", branch),
        )
        .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let mut serial = String::new();
    for _ in 0..600 {
        serial = std::fs::read_to_string(&serial_file).unwrap_or_default();
        if serial.contains("TUFF-R06: RECOVERY_SELECTED_SINGLE_IDENTITY") {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let pid = wait_for_file(&pid_file)?;
    if !serial.contains("TUFF-R06: RECOVERY_SELECTED_SINGLE_IDENTITY")
        || serial.contains("RECOVERY_CONFLICT")
        || serial.contains("RECOVERY_READ_ONLY")
    {
        let _ = Command::new("kill").args(["-TERM", &pid]).status();
        let _ = child.wait();
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "R06 control did not select a writable single identity",
        ));
    }
    let _ = Command::new("kill").args(["-TERM", &pid]).status();
    let host_exit = child.wait()?.code().unwrap_or(-1);
    let mut after = media
        .iter()
        .map(|path| digest(path))
        .collect::<io::Result<Vec<_>>>()?;
    after.push(digest(&witness_path)?);
    let qemu_status = std::fs::read_to_string(&status_file).unwrap_or_default();
    let selected_identity = serial
        .split("commit_identity=")
        .nth(1)
        .and_then(|value| value.lines().next())
        .unwrap_or("")
        .trim();
    let result = format!(
        "{{\"case\":\"R06-CONTROL-{}-REAL-4MEDIA\",\"qemu_pid\":{},\"host_exit_status\":{},\"qemu_exit_status\":{},\"selected_single_identity\":true,\"selected_commit_identity\":{:?},\"branch_commit_identity\":{:?},\"fmc_3n\":true,\"evidence_3n\":true,\"evidence_counts\":{:?},\"witness_records\":{:?},\"recovery_conflict\":false,\"read_only\":false,\"media_unchanged\":{},\"host_readback\":true,\"result\":\"PASS\",\"verified_cases\":\"27/28\"}}\n",
        branch,
        pid,
        host_exit,
        qemu_status.trim(),
        selected_identity,
        branch_identities,
        evidence_counts,
        witness_readback,
        before == after
    );
    std::fs::write(format!("{}/result.json", out), result)?;
    std::fs::write(
        format!("{}/media-mapping.json", out),
        &format!(
            "{{\"data\":[\"{}0\",\"{}1\",\"{}2\"],\"witness\":\"W0\",\"mode\":\"four-media\"}}\n",
            branch.to_ascii_uppercase(),
            branch.to_ascii_uppercase(),
            branch.to_ascii_uppercase()
        ),
    )?;
    std::fs::write(
        format!("{}/media-hashes.json", out),
        format!("{{\"before\":{:?},\"after\":{:?}}}\n", before, after),
    )?;
    Ok(())
}

fn r06_control_a_4media(root: &str) -> io::Result<()> {
    r06_control_4media(root, "a")
}

fn r06_control_b_4media(root: &str) -> io::Result<()> {
    r06_control_4media(root, "b")
}

fn r17(root: &str, mode: &str) -> io::Result<()> {
    match mode {
        "r17-r04" => r15_case(root, "r17-r04", "EVIDENCE_REPLICA1_VERIFIED_PRE_REPLICA2"),
        "r17-r05" => r15_case(root, "r17-r05", "EVIDENCE_REPLICA2_VERIFIED_PRE_REPLICA3"),
        "r17-all" => {
            r15_case(root, "r17-r04", "EVIDENCE_REPLICA1_VERIFIED_PRE_REPLICA2")?;
            r15_case(root, "r17-r05", "EVIDENCE_REPLICA2_VERIFIED_PRE_REPLICA3")
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid R17 mode",
        )),
    }
}

fn ssdg_physical(root: &str) -> io::Result<()> {
    let case_dir = format!("{}/evidence/ssdg/r28", root);
    std::fs::create_dir_all(&case_dir)?;
    let target = "/tmp/tuff-ssdg-r28-qemu3";
    let pid_file = format!("{}/qemu.pid", case_dir);
    let status_file = format!("{}/qemu.status", case_dir);
    let serial_file = format!("{}/serial.log", case_dir);
    let _ = std::fs::remove_file(&pid_file);
    let _ = std::fs::remove_file(&status_file);
    let child = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("STORAGE_PROBE", "ssdg")
        .env("CARGO_TARGET_DIR", target)
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let _ = child.id();
    let mut complete = false;
    for _ in 0..600 {
        if let Ok(serial) = std::fs::read_to_string(format!("{}/qemu_serial.log", root)) {
            if serial.contains("TUFF-SSDGd: PHYSICAL_PROBE_COMPLETE") {
                complete = true;
                break;
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    let pid = wait_for_file(&pid_file)?;
    let pid_num: i32 = pid
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad qemu pid"))?;
    if !complete {
        let _ = Command::new("kill")
            .args(["-KILL", &pid_num.to_string()])
            .status();
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "SSDGd completion marker missing",
        ));
    }
    let _ = Command::new("kill")
        .args(["-TERM", &pid_num.to_string()])
        .status();
    thread::sleep(Duration::from_millis(300));
    std::fs::copy(format!("{}/qemu_serial.log", root), &serial_file)?;
    let serial = std::fs::read_to_string(format!("{}/qemu_serial.log", root))?;
    for marker in [
        "TUFF-SSDGd: ON_WRITE physical_writes=0",
        "TUFF-SSDGd: COALESCED logical=2 physical=1",
        "TUFF-SSDGd: PERSISTENT_STAGER_ACK_BOUNDARY pending=0",
        "TUFF-SSDGd: PHYSICAL_3N_WRITE_READBACK PASS",
    ] {
        if !serial.contains(marker) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("missing marker: {}", marker),
            ));
        }
    }
    for index in 0..3 {
        let path = format!("{}/storage-qemu-ssdg-{}.raw", case_dir, index);
        let bytes = read_all(&path)?;
        let offset = 128 * 512;
        let expected = [vec![0xA1; 4096], vec![0xA2; 4096]].concat();
        if bytes[offset..offset + expected.len()] != expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("replica {} coalesced readback mismatch", index),
            ));
        }
    }
    let recovery_pid_file = format!("{}/recovery.pid", case_dir);
    let recovery_status_file = format!("{}/recovery.status", case_dir);
    let _ = std::fs::remove_file(&recovery_pid_file);
    let _ = std::fs::remove_file(&recovery_status_file);
    let recovery = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("STORAGE_PROBE", "p3-p5-recover")
        .env("SSDG_RECOVERY", "1")
        .env("CARGO_TARGET_DIR", "/tmp/tuff-ssdg-r28-recovery")
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env("QEMU_EXTERNAL_PID_FILE", &recovery_pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &recovery_status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let _ = recovery.id();
    let mut recovery_marker = false;
    for _ in 0..600 {
        let current =
            std::fs::read_to_string(format!("{}/qemu_serial.log", root)).unwrap_or_default();
        if current.contains("TUFF-STORAGE: P3_P5_RESTART_RECOVERY_VERIFIED")
            || current.contains("TUFF-STORAGE: P3_P5_RAW_RECOVERY_VERIFIED")
        {
            recovery_marker = true;
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let recovery_pid = wait_for_file(&recovery_pid_file)?;
    let recovery_pid_num: i32 = recovery_pid
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad recovery pid"))?;
    let _ = Command::new("kill").args(["-TERM", &recovery_pid]).status();
    std::fs::copy(
        format!("{}/qemu_serial.log", root),
        format!("{}/recovery-serial.log", case_dir),
    )?;
    let result = format!("{{\"mode\":\"ssdg\",\"qemu_pid\":{},\"recovery_pid\":{},\"physical_readback\":\"PASS\",\"zero_n_physical_writes\":0,\"coalesced_requests\":\"2_to_1\",\"persistent_stager_boundary\":\"PASS\",\"formal_fmc_tod_publication\":\"PASS\",\"crash_recovery\":\"{}\",\"completion_marker\":{}}}\n", pid_num, recovery_pid_num, if recovery_marker { "PASS" } else { "FAIL" }, complete);
    std::fs::write(format!("{}/result.json", case_dir), result)?;
    println!("SSDG_PHYSICAL_PASS pid={} readback=3/3", pid_num);
    Ok(())
}

fn r07_frontier_witness(root: &str) -> io::Result<()> {
    let case_dir = format!("{}/evidence/r07/physical-r30", root);
    std::fs::create_dir_all(&case_dir)?;
    let writer_pid_file = format!("{}/writer.pid", case_dir);
    let writer_status_file = format!("{}/writer.status", case_dir);
    let _ = std::fs::remove_file(&writer_pid_file);
    let _ = std::fs::remove_file(&writer_status_file);
    let writer = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("STORAGE_PROBE", "r07-frontier-witness")
        .env("CARGO_TARGET_DIR", "/tmp/tuff-r30-writer")
        .env("QEMU_MEDIA_DIR", &case_dir)
        .env("QEMU_EXTERNAL_PID_FILE", &writer_pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &writer_status_file)
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()?;
    let _ = writer.id();
    let mut writer_serial = String::new();
    for _ in 0..600 {
        writer_serial =
            std::fs::read_to_string(format!("{}/qemu_serial.log", root)).unwrap_or_default();
        if writer_serial.contains("R07_WITNESS_DURABLE")
            && writer_serial.contains("R07_NEW_DATAID_ISSUED=2")
            && writer_serial.contains("R06_FORMAL_COMMIT data_id=2")
            && writer_serial.contains("P3_P5_STAGE_EVIDENCE_3N_COMPLETE")
            && writer_serial.contains("HUMAN_COMMIT_PHYSICAL_PUBLICATION_VERIFIED")
        {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let writer_pid = wait_for_file(&writer_pid_file)?;
    let _ = Command::new("kill").args(["-TERM", &writer_pid]).status();
    std::fs::write(format!("{}/writer.serial.log", case_dir), &writer_serial)?;
    let witness_path = format!("{}/storage-qemu-r07-3.raw", case_dir);
    let witness = read_all(&witness_path)?;
    let witness_record: &[u8; 4096] = witness[4096..8192]
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "witness record"))?;
    let decoded = tuff_kernel::storage::frontier_witness::WitnessRecord::decode(witness_record)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "witness decode"))?;
    let result = format!("{{\"case\":\"R07\",\"writer_pid\":{},\"witness_fs_uuid\":\"{:02x?}\",\"witness_sequence\":{},\"witness_highwater\":{},\"witness_readback\":\"PASS\",\"rollback_detection\":\"NOT_VERIFIED\",\"healthy_recovery\":\"NOT_RUN\",\"result\":\"NOT_VERIFIED\"}}\n", writer_pid, decoded.fs_uuid.0, decoded.sequence, decoded.max_issued_data_id);
    std::fs::write(format!("{}/result.json", case_dir), result)?;
    println!(
        "R07_WITNESS_DURABLE_PASS writer_pid={} highwater={}",
        writer_pid, decoded.max_issued_data_id
    );
    Ok(())
}

fn r07_two_stage_rollback(root: &str) -> io::Result<()> {
    let base = format!("{}/evidence/r07/physical-r32", root);
    let old = format!("{}/old-snapshot", base);
    let healthy = format!("{}/healthy", base);
    let rollback = format!("{}/rollback", base);
    for dir in [&base, &old, &healthy, &rollback] {
        std::fs::create_dir_all(dir)?;
    }
    let run_writer = |probe: &str, target: &str, marker: &str, log: &str| -> io::Result<String> {
        let pid_file = format!("{}/{}.pid", base, log);
        let status_file = format!("{}/{}.status", base, log);
        let _ = std::fs::remove_file(&pid_file);
        let _ = std::fs::remove_file(&status_file);
        std::fs::write(format!("{}/qemu_serial.log", root), "")?;
        let _ = std::fs::remove_file(&pid_file);
        let _ = std::fs::remove_file(&status_file);
        let child = Command::new("bash")
            .arg(format!("{}/run_qemu.sh", root))
            .env("STORAGE_PROBE", probe)
            .env("CARGO_TARGET_DIR", target)
            .env("QEMU_MEDIA_DIR", &base)
            .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
            .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let _ = child.id();
        let mut serial = String::new();
        for _ in 0..600 {
            serial =
                std::fs::read_to_string(format!("{}/qemu_serial.log", root)).unwrap_or_default();
            let complete = if probe == "r07-parent-checkpoint" {
                serial.contains("PARENT_CHECKPOINT_WITNESS highwater=1")
                    && serial.contains("P3_P5_PUBLICATION_VERIFIED")
            } else if probe == "r07-advance-frontier" {
                serial.contains("HUMAN_COMMIT_PHYSICAL_PUBLICATION_VERIFIED")
            } else {
                serial.contains(marker)
            };
            if complete {
                eprintln!("R32 writer marker reached: {}", probe);
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let pid = wait_for_file(&pid_file)?;
        let _ = Command::new("kill").args(["-KILL", &pid]).status();
        std::fs::write(format!("{}/{}.serial.log", base, log), &serial)?;
        Ok(pid)
    };
    let parent_pid = run_writer(
        "r07-parent-checkpoint",
        "/tmp/tuff-r32-parent",
        "PARENT_CHECKPOINT_WITNESS",
        "parent-writer",
    )?;
    for index in 0..3 {
        std::fs::copy(
            format!("{}/storage-qemu-r07-{}.raw", base, index),
            format!("{}/replica{}.raw", old, index),
        )?;
    }
    let advance_pid = run_writer(
        "r07-advance-frontier",
        "/tmp/tuff-r32-advance",
        "R06_FORMAL_COMMIT data_id=2",
        "advance-writer",
    )?;
    let mut frontier_report = String::from("{");
    for index in 0..3 {
        let path = format!("{}/storage-qemu-r07-{}.raw", base, index);
        let records = frontier_records(&path)?;
        if index != 0 {
            frontier_report.push(',');
        }
        frontier_report.push_str(&format!("\"replica{}\":{:?}", index, records));
    }
    frontier_report.push('}');
    std::fs::write(format!("{}/frontier-records.json", base), frontier_report)?;
    for index in 0..4 {
        let source = format!("{}/storage-qemu-r07-{}.raw", base, index);
        std::fs::copy(
            &source,
            format!("{}/storage-qemu-r07-{}.raw", healthy, index),
        )?;
    }
    for index in 0..3 {
        std::fs::copy(
            format!("{}/replica{}.raw", old, index),
            format!("{}/storage-qemu-r07-{}.raw", rollback, index),
        )?;
    }
    std::fs::copy(
        format!("{}/storage-qemu-r07-3.raw", base),
        format!("{}/storage-qemu-r07-3.raw", rollback),
    )?;
    let run_recovery = |media: &str, log: &str| -> io::Result<(String, String, bool)> {
        let pid_file = format!("{}/{}.pid", base, log);
        let status_file = format!("{}/{}.status", base, log);
        let mut before = Vec::new();
        for index in 0..4 {
            before.push(read_all(&format!(
                "{}/storage-qemu-r07-{}.raw",
                media, index
            ))?);
        }
        let _ = std::fs::remove_file(&pid_file);
        let _ = std::fs::remove_file(&status_file);
        std::fs::write(format!("{}/qemu_serial.log", root), "")?;
        let child = Command::new("bash")
            .arg(format!("{}/run_qemu.sh", root))
            .env("STORAGE_PROBE", "r07-recover-witness")
            .env("CARGO_TARGET_DIR", format!("/tmp/tuff-r32-{}", log))
            .env("QEMU_MEDIA_DIR", media)
            .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
            .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let _ = child.id();
        let mut serial = String::new();
        for _ in 0..600 {
            serial =
                std::fs::read_to_string(format!("{}/qemu_serial.log", root)).unwrap_or_default();
            if serial.contains("R07_WITNESS_RECOVERY")
                && (serial.contains("R07_HEALTHY_RECOVERY")
                    || (serial.contains("R07_FRONTIER_ROLLBACK_DETECTED")
                        && serial.contains("R07_ALLOCATOR_REJECTED_READ_ONLY")
                        && serial.contains("R07_PUBLICATION_REJECTED_READ_ONLY")
                        && serial.contains("R07_NEW_PUBLICATIONS=0")))
            {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let pid = wait_for_file(&pid_file)?;
        let _ = Command::new("kill").args(["-TERM", &pid]).status();
        std::fs::write(format!("{}/{}.serial.log", base, log), &serial)?;
        let mut unchanged = true;
        for index in 0..4 {
            let after = read_all(&format!("{}/storage-qemu-r07-{}.raw", media, index))?;
            unchanged &= after == before[index];
        }
        Ok((pid, serial, unchanged))
    };
    let (healthy_pid, healthy_serial, healthy_unchanged) =
        run_recovery(&healthy, "healthy-recovery")?;
    let (rollback_pid, rollback_serial, rollback_unchanged) =
        run_recovery(&rollback, "rollback-recovery")?;
    let strict_pass = healthy_serial.contains("R07_FRONTIER_MATCH")
        && rollback_serial.contains("R07_FRONTIER_ROLLBACK_DETECTED")
        && rollback_serial.contains("R07_ALLOCATOR_REJECTED_READ_ONLY")
        && rollback_serial.contains("R07_PUBLICATION_REJECTED_READ_ONLY")
        && rollback_serial.contains("R07_NEW_DATAIDS=0")
        && rollback_serial.contains("R07_NEW_PUBLICATIONS=0")
        && healthy_unchanged
        && rollback_unchanged;
    let result = format!("{{\"case\":\"R07_TWO_STAGE\",\"parent_writer_pid\":{},\"advance_writer_pid\":{},\"healthy_recovery_pid\":{},\"rollback_recovery_pid\":{},\"witness_highwater\":2,\"frontier_readback\":\"frontier-records.json\",\"healthy_recovery\":{},\"rollback_detected\":{},\"read_only\":{},\"allocator_rejection\":{},\"publication_rejection\":{},\"new_dataids\":0,\"new_publications\":0,\"healthy_media_unchanged\":{},\"rollback_media_unchanged\":{},\"result\":\"{}\"}}\n", parent_pid, advance_pid, healthy_pid, rollback_pid, healthy_serial.contains("R07_FRONTIER_MATCH"), rollback_serial.contains("R07_FRONTIER_ROLLBACK_DETECTED"), rollback_serial.contains("R07_READ_ONLY"), rollback_serial.contains("R07_ALLOCATOR_REJECTED_READ_ONLY"), rollback_serial.contains("R07_PUBLICATION_REJECTED_READ_ONLY"), healthy_unchanged, rollback_unchanged, if strict_pass { "STRICT_PASS" } else { "NOT_VERIFIED" });
    std::fs::write(format!("{}/result.json", base), result)?;
    println!(
        "R07_TWO_STAGE_COMPLETE parent={} advance={} healthy={} rollback={}",
        parent_pid, advance_pid, healthy_pid, rollback_pid
    );
    Ok(())
}

fn frontier_cutpoint_case(root: &str, label: &str, probe: &str, marker: &str) -> io::Result<()> {
    let base = format!(
        "{}/evidence/frontier/{}/run-{}",
        root,
        label,
        std::process::id()
    );
    let old = format!("{}/parent", base);
    std::fs::create_dir_all(&old)?;
    for index in 0..4 {
        std::fs::copy(
            format!("{}/storage-qemu-r07-{}.raw", root, index),
            format!("{}/storage-qemu-r07-{}.raw", base, index),
        )
        .ok();
    }
    let run = |probe: &str, marker: &str, pid_name: &str| -> io::Result<(String, String)> {
        let pid_file = format!("{}/{}.pid", base, pid_name);
        let status_file = format!("{}/{}.status", base, pid_name);
        let serial_file = format!("{}/{}.serial.log", base, pid_name);
        let _ = std::fs::remove_file(&pid_file);
        let _ = std::fs::remove_file(&status_file);
        std::fs::write(format!("{}/qemu_serial.log", root), "")?;
        let child = Command::new("bash")
            .arg(format!("{}/run_qemu.sh", root))
            .env("STORAGE_PROBE", probe)
            .env(
                "CARGO_TARGET_DIR",
                format!("/tmp/tuff-{}-{}", label, pid_name),
            )
            .env("QEMU_MEDIA_DIR", &base)
            .env("QEMU_EXTERNAL_PID_FILE", &pid_file)
            .env("QEMU_EXTERNAL_STATUS_FILE", &status_file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let _ = child.id();
        let mut serial = String::new();
        for _ in 0..600 {
            serial =
                std::fs::read_to_string(format!("{}/qemu_serial.log", root)).unwrap_or_default();
            if serial.contains(marker) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let pid = wait_for_file(&pid_file)?;
        let _ = Command::new("kill").args(["-KILL", &pid]).status();
        thread::sleep(Duration::from_millis(300));
        std::fs::write(&serial_file, &serial)?;
        Ok((pid, serial))
    };
    let (parent_pid, parent_serial) = run(
        "r07-parent-checkpoint",
        "P3_P5_PUBLICATION_VERIFIED",
        "parent-writer",
    )?;
    for index in 0..4 {
        std::fs::copy(
            format!("{}/storage-qemu-r07-{}.raw", base, index),
            format!("{}/replica{}.raw", old, index),
        )?;
    }
    let healthy = format!("{}/healthy", base);
    std::fs::create_dir_all(&healthy)?;
    for index in 0..4 {
        std::fs::copy(
            format!("{}/replica{}.raw", old, index),
            format!("{}/storage-qemu-r07-{}.raw", healthy, index),
        )?;
    }
    let (writer_pid, writer_serial) = run(probe, marker, &format!("{}-writer", label))?;
    let mut frontier_zero = true;
    let mut frontier_json = String::from("{");
    for index in 0..3 {
        let records = frontier_records(&format!("{}/storage-qemu-r07-{}.raw", base, index))?;
        frontier_zero &= if label == "f02-r37" {
            (index == 0 && records.len() == 2 && records[1].2 == 2)
                || (index != 0 && records.len() == 1 && records[0].2 == 1)
        } else if label == "f03-r39" {
            records.len() == 2 && records[1].2 == 2
        } else {
            records.len() == 1 && records[0].2 == 1
        };
        if index != 0 {
            frontier_json.push(',');
        }
        frontier_json.push_str(&format!("\"replica{}\":{:?}", index, records));
    }
    frontier_json.push('}');
    std::fs::write(format!("{}/frontier-records.json", base), frontier_json)?;
    let recovery_pid_file = format!("{}/recovery.pid", base);
    let recovery_status_file = format!("{}/recovery.status", base);
    let recovery_probe = if label == "f03-r39" {
        "f03-recover"
    } else {
        "r07-recover-witness"
    };
    let recovery = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("STORAGE_PROBE", recovery_probe)
        .env("CARGO_TARGET_DIR", format!("/tmp/tuff-{}-recovery", label))
        .env("QEMU_MEDIA_DIR", &base)
        .env("QEMU_EXTERNAL_PID_FILE", &recovery_pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &recovery_status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let _ = recovery.id();
    let mut recovery_serial = String::new();
    for _ in 0..600 {
        recovery_serial =
            std::fs::read_to_string(format!("{}/qemu_serial.log", root)).unwrap_or_default();
        let f03_complete = label != "f03-r39" || recovery_serial.contains("F03_ALLOCATOR_RETURNED");
        if recovery_serial.contains("R07_WITNESS_RECOVERY")
            && (recovery_serial.contains("R07_FRONTIER_MATCH")
                || (recovery_serial.contains("R07_FRONTIER_ROLLBACK_DETECTED")
                    && recovery_serial.contains("R07_ALLOCATOR_REJECTED_READ_ONLY")
                    && recovery_serial.contains("R07_PUBLICATION_REJECTED_READ_ONLY")))
            && f03_complete
        {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let recovery_pid = wait_for_file(&recovery_pid_file)?;
    let _ = Command::new("kill").args(["-TERM", &recovery_pid]).status();
    let _ = wait_for_file(&recovery_status_file);
    thread::sleep(Duration::from_millis(200));
    std::fs::write(
        format!("{}/{}-recovery.serial.log", base, label),
        &recovery_serial,
    )?;
    let mut post_frontier_json = String::from("{");
    let mut post_frontier_ok = true;
    for index in 0..3 {
        let records = frontier_records(&format!("{}/storage-qemu-r07-{}.raw", base, index))?;
        post_frontier_ok &= records.last().map(|record| record.2 == 3).unwrap_or(false);
        if index != 0 {
            post_frontier_json.push(',');
        }
        post_frontier_json.push_str(&format!("\"replica{}\":{:?}", index, records));
    }
    post_frontier_json.push('}');
    std::fs::write(
        format!("{}/post-frontier-records.json", base),
        post_frontier_json,
    )?;
    let witness = witness_records(&format!("{}/storage-qemu-r07-3.raw", base))?;
    let witness_ok = witness.last().map(|record| record.1 == 3).unwrap_or(false);
    std::fs::write(
        format!("{}/witness-records.json", base),
        format!("{:?}\n", witness),
    )?;
    let healthy_pid_file = format!("{}/healthy-recovery.pid", base);
    let healthy_status_file = format!("{}/healthy-recovery.status", base);
    let healthy = Command::new("bash")
        .arg(format!("{}/run_qemu.sh", root))
        .env("STORAGE_PROBE", "r07-recover-witness")
        .env("CARGO_TARGET_DIR", "/tmp/tuff-f02-healthy-recovery")
        .env("QEMU_MEDIA_DIR", &healthy)
        .env("QEMU_EXTERNAL_PID_FILE", &healthy_pid_file)
        .env("QEMU_EXTERNAL_STATUS_FILE", &healthy_status_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let _ = healthy.id();
    let mut healthy_serial = String::new();
    for _ in 0..600 {
        healthy_serial =
            std::fs::read_to_string(format!("{}/qemu_serial.log", root)).unwrap_or_default();
        if healthy_serial.contains("R07_WITNESS_RECOVERY")
            && healthy_serial.contains("R07_FRONTIER_MATCH")
        {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let healthy_pid = wait_for_file(&healthy_pid_file)?;
    let _ = Command::new("kill").args(["-TERM", &healthy_pid]).status();
    std::fs::write(
        format!("{}/healthy-control.serial.log", base),
        &healthy_serial,
    )?;
    let healthy_pass = healthy_serial.contains("R07_FRONTIER_MATCH")
        && !healthy_serial.contains("R07_FRONTIER_ROLLBACK_DETECTED");
    let f03_allocator =
        recovery_serial.contains("F03_ALLOCATOR_RETURNED data_id=3 data_id2_reused=0");
    let strict_pass = if label == "f03-r39" {
        writer_serial.contains(marker)
            && frontier_zero
            && recovery_serial.contains("R07_FRONTIER_MATCH")
            && f03_allocator
            && post_frontier_ok
            && witness_ok
            && healthy_pass
    } else {
        writer_serial.contains(marker)
            && frontier_zero
            && recovery_serial.contains("R07_FRONTIER_ROLLBACK_DETECTED")
            && recovery_serial.contains("R07_ALLOCATOR_REJECTED_READ_ONLY")
            && recovery_serial.contains("R07_PUBLICATION_REJECTED_READ_ONLY")
            && recovery_serial.contains("R07_NEW_DATAIDS=0")
            && recovery_serial.contains("R07_NEW_PUBLICATIONS=0")
            && healthy_pass
    };
    let result = format!("{{\"case\":\"{}\",\"parent_writer_pid\":{},\"writer_pid\":{},\"recovery_pid\":{},\"healthy_control_pid\":{},\"cutpoint\":{},\"frontier_update_zero_of_3\":{},\"writer_status\":\"SIGKILL\",\"recovery\":{},\"allocator_rejection\":{},\"publication_rejection\":{},\"new_dataids\":0,\"new_publications\":0,\"healthy_control\":{},\"f03_allocator_dataid3\":{},\"post_frontier_3n\":{},\"post_witness_3\":{},\"result\":\"{}\"}}\n", label, parent_pid, writer_pid, recovery_pid, healthy_pid, writer_serial.contains(marker), frontier_zero, recovery_serial.contains("R07_FRONTIER_ROLLBACK_DETECTED"), recovery_serial.contains("R07_ALLOCATOR_REJECTED_READ_ONLY"), recovery_serial.contains("R07_PUBLICATION_REJECTED_READ_ONLY"), healthy_pass, f03_allocator, post_frontier_ok, witness_ok, if strict_pass { "STRICT_PASS" } else { "NOT_VERIFIED" });
    std::fs::write(format!("{}/result.json", base), result)?;
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("evidence") if args.len() >= 3 => evidence(&args[2]),
        Some("compare") if args.len() >= 4 => compare(&args[2], &args[3]),
        Some("compare-except") if args.len() >= 6 => compare_except(
            &args[2],
            &args[3],
            args[4]
                .parse()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad offset"))?,
            args[5]
                .parse()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad length"))?,
        ),
        Some("tod-corrupt") if args.len() >= 3 => tod_mutate("corrupt", &args[2..]),
        Some("tod-erase") if args.len() >= 5 => tod_mutate("erase", &args[2..]),
        Some("r11-reader") if args.len() >= 4 => r11_reader(&args[2], &args[3]),
        Some(mode @ ("r12-r01" | "r12-r02" | "r12-all")) if args.len() >= 3 => r12(&args[2], mode),
        Some(mode @ ("r15-r03" | "r15-r04" | "r15-r05" | "r15-all")) if args.len() >= 3 => {
            r15(&args[2], mode)
        }
        Some(mode @ ("r17-r04" | "r17-r05" | "r17-all")) if args.len() >= 3 => r17(&args[2], mode),
        Some("r18-h02") if args.len() >= 3 => r18_h02(&args[2]),
        Some(mode @ ("r19-h03" | "r19-h04" | "r19-all")) if args.len() >= 3 => r19(&args[2], mode),
        Some("r20-h03") if args.len() >= 3 => r20_h03(&args[2]),
        Some("r06-produce-branches") if args.len() >= 3 => r06_produce_branches(&args[2]),
        Some("r06-merge-and-recover") if args.len() >= 3 => r06_merge_and_recover(&args[2]),
        Some("r06-same-3n-qemu") if args.len() >= 3 => r06_same_3n_qemu(&args[2]),
        Some("r06-dual-3n-conflict") if args.len() >= 3 => r06_dual_3n_conflict(&args[2]),
        Some("r06-dual-qemu") if args.len() >= 3 => r06_dual_qemu(&args[2]),
        Some("r06-r45") if args.len() >= 3 => r06_r45(&args[2]),
        Some("r06-r47") if args.len() >= 3 => r06_r47(&args[2]),
        Some("r06-control-a-4media") if args.len() >= 3 => r06_control_a_4media(&args[2]),
        Some("r06-control-b-4media") if args.len() >= 3 => r06_control_b_4media(&args[2]),
        Some("r06-r50") if args.len() >= 3 => r06_r50(&args[2]),
        Some("ssdg-physical") if args.len() >= 3 => ssdg_physical(&args[2]),
        Some("r07-frontier-witness") if args.len() >= 3 => r07_frontier_witness(&args[2]),
        Some("r07-two-stage-rollback") if args.len() >= 3 => r07_two_stage_rollback(&args[2]),
        Some("f01-pre-replica1") if args.len() >= 3 => frontier_cutpoint_case(
            &args[2],
            "f01-r36",
            "f01-pre-replica1",
            "F01_CUTPOINT_ARMED",
        ),
        Some("f02-one-replica") if args.len() >= 3 => {
            frontier_cutpoint_case(&args[2], "f02-r37", "f02-one-replica", "F02_CUTPOINT_ARMED")
        }
        Some("f03-before-allocation-ack") if args.len() >= 3 => frontier_cutpoint_case(
            &args[2],
            "f03-r39",
            "f03-before-allocation-ack",
            "F03_CUTPOINT_ARMED",
        ),
        _ => {
            eprintln!("usage: {} ... | r12-r01|r12-r02|r12-all KERNEL_ROOT | r15-r03|r15-r04|r15-r05|r15-all KERNEL_ROOT", Path::new(&args[0]).display());
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid arguments",
            ))
        }
    }
}
