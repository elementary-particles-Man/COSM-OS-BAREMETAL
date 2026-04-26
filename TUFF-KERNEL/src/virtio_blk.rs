//! Minimal VirtIO block installation boundary.
//!
//! This file restores the `virtio_blk` module referenced by `main.rs` and places
//! encryption at the write boundary. The current implementation is intentionally
//! conservative: it prepares encrypted 4 KiB sectors and logs the intended write
//! path without issuing unsafe device-specific writes until the VirtIO queue/MMIO
//! contract is completed.

use crate::crypto::{self, SECTOR_SIZE};
use crate::serial_println;

pub struct VirtioBlk {
    device_id: u64,
}

impl VirtioBlk {
    pub const fn new(device_id: u64) -> Self {
        Self { device_id }
    }

    pub fn perform_installation(&self) {
        serial_println!(
            "TUFF-COMMANDER [VIRTIO-01]: Preparing encrypted installation stream for device 0x{:x}",
            self.device_id
        );

        let crypto = crypto::bootstrap_crypto();

        // Sector 0: bootstrap marker. This is the first durable proof that the
        // installer path is passing through the 4 KiB encryption boundary.
        let mut sector0 = [0u8; SECTOR_SIZE];
        write_ascii(&mut sector0, 0, b"TUFF-OS-BAREMETAL\0");
        write_ascii(&mut sector0, 32, b"ENCRYPTED-INSTALL-BOUNDARY\0");
        write_u64_le(&mut sector0, 128, self.device_id);
        write_u64_le(&mut sector0, 136, SECTOR_SIZE as u64);

        let plaintext_probe = sector0[0];
        crypto.encrypt_sector(0, &mut sector0);

        if sector0[0] == plaintext_probe {
            serial_println!("=> VIRTIO Install Boundary FAILED: first byte unchanged after encryption.");
            panic!("encrypted install sector check failed");
        }

        self.write_sector_encrypted(0, &sector0);

        // Sector 1: deterministic install manifest placeholder.
        let mut sector1 = [0u8; SECTOR_SIZE];
        write_ascii(&mut sector1, 0, b"TUFF-INSTALL-MANIFEST\0");
        write_ascii(&mut sector1, 64, b"crypto=chacha20-4k-sector;status=bootstrap\0");
        crypto.encrypt_sector(1, &mut sector1);
        self.write_sector_encrypted(1, &sector1);

        serial_println!("=> VIRTIO Install Boundary: encrypted sector stream prepared.");
    }

    fn write_sector_encrypted(&self, sector_index: u64, sector: &[u8; SECTOR_SIZE]) {
        // TODO: Replace this staging log with the actual VirtIO descriptor queue
        // submission once BAR/queue discovery is wired. Keeping the boundary here
        // prevents plaintext installation data from becoming the default path.
        let checksum = rolling_probe(sector);
        serial_println!(
            "=> VIRTIO encrypted sector staged: dev=0x{:x}, sector={}, bytes={}, probe=0x{:08x}",
            self.device_id,
            sector_index,
            SECTOR_SIZE,
            checksum
        );
    }
}

fn write_ascii(dst: &mut [u8; SECTOR_SIZE], offset: usize, src: &[u8]) {
    if offset >= SECTOR_SIZE {
        return;
    }
    let max = core::cmp::min(src.len(), SECTOR_SIZE - offset);
    dst[offset..offset + max].copy_from_slice(&src[..max]);
}

fn write_u64_le(dst: &mut [u8; SECTOR_SIZE], offset: usize, value: u64) {
    if offset + 8 > SECTOR_SIZE {
        return;
    }
    dst[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn rolling_probe(data: &[u8; SECTOR_SIZE]) -> u32 {
    let mut acc = 0x811c_9dc5u32;
    for byte in data.iter() {
        acc ^= *byte as u32;
        acc = acc.wrapping_mul(0x0100_0193);
    }
    acc
}
