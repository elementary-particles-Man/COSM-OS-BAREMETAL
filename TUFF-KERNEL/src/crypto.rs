//! Bare-metal 4 KiB sector encryption for TUFF-KERNEL.
//!
//! This module is intentionally `no_std`, allocation-free, and dependency-free.
//! It provides a deterministic ChaCha20 keystream over fixed 4096-byte sectors.
//! The first integration target is the installation/write boundary; higher-level
//! TUFF-FS/CSE metadata can later choose the master key and sector counter policy.

use crate::serial_println;

pub const SECTOR_SIZE: usize = 4096;
pub const KEY_BYTES: usize = 32;
pub const NONCE_BYTES: usize = 12;

#[derive(Clone, Copy)]
pub struct MasterKey(pub [u8; KEY_BYTES]);

#[derive(Clone, Copy)]
pub struct SectorNonce(pub [u8; NONCE_BYTES]);

#[derive(Clone, Copy)]
pub struct SectorCrypto {
    key: MasterKey,
}

impl SectorCrypto {
    pub const fn new(key: MasterKey) -> Self {
        Self { key }
    }

    /// Encrypt or decrypt a sector in place.
    ///
    /// ChaCha20 is a stream cipher: encryption and decryption are the same XOR
    /// operation. `sector_index` must be unique per key for persistent writes.
    pub fn apply_sector(&self, sector_index: u64, block: &mut [u8; SECTOR_SIZE]) {
        let nonce = sector_nonce(sector_index);
        chacha20_xor(&self.key.0, &nonce.0, 0, block);
    }

    pub fn encrypt_sector(&self, sector_index: u64, block: &mut [u8; SECTOR_SIZE]) {
        self.apply_sector(sector_index, block);
    }

    pub fn decrypt_sector(&self, sector_index: u64, block: &mut [u8; SECTOR_SIZE]) {
        self.apply_sector(sector_index, block);
    }
}

/// Current bootstrap key.
///
/// This is deliberately bootstrap-only. Production boot must replace it with a
/// key derived from the TUFF master key / physical possession path.
pub const BOOTSTRAP_MASTER_KEY: MasterKey = MasterKey([
    0x54, 0x55, 0x46, 0x46, 0x2d, 0x4f, 0x53, 0x2d,
    0x42, 0x41, 0x52, 0x45, 0x4d, 0x45, 0x54, 0x41,
    0x4c, 0x2d, 0x43, 0x53, 0x45, 0x2d, 0x56, 0x30,
    0x30, 0x30, 0x31, 0x2d, 0x4b, 0x45, 0x59, 0x21,
]);

pub fn bootstrap_crypto() -> SectorCrypto {
    SectorCrypto::new(BOOTSTRAP_MASTER_KEY)
}

pub fn self_test() {
    serial_println!("TUFF-COMMANDER [CSE-01]: Initializing 4KB sector encryption boundary...");

    let crypto = bootstrap_crypto();
    let mut sector = [0u8; SECTOR_SIZE];
    for (idx, byte) in sector.iter_mut().enumerate() {
        *byte = (idx as u8).wrapping_mul(17).wrapping_add(0x5a);
    }

    let original = sector;
    crypto.encrypt_sector(0, &mut sector);

    if sector == original {
        serial_println!("=> CSE Self-test FAILED: ciphertext equals plaintext.");
        panic!("TUFF-CSE encryption self-test failed");
    }

    crypto.decrypt_sector(0, &mut sector);

    if sector != original {
        serial_println!("=> CSE Self-test FAILED: decrypted sector mismatch.");
        panic!("TUFF-CSE decrypt self-test failed");
    }

    serial_println!("=> CSE Self-test Passed. 4KB sector encryption active.");
}

fn sector_nonce(sector_index: u64) -> SectorNonce {
    let mut nonce = [0u8; NONCE_BYTES];
    nonce[0..4].copy_from_slice(b"TUF0");
    nonce[4..12].copy_from_slice(&sector_index.to_le_bytes());
    SectorNonce(nonce)
}

fn chacha20_xor(key: &[u8; KEY_BYTES], nonce: &[u8; NONCE_BYTES], initial_counter: u32, data: &mut [u8]) {
    let mut counter = initial_counter;
    let mut offset = 0usize;

    while offset < data.len() {
        let block = chacha20_block(key, nonce, counter);
        counter = counter.wrapping_add(1);

        let remaining = data.len() - offset;
        let take = if remaining < 64 { remaining } else { 64 };
        for i in 0..take {
            data[offset + i] ^= block[i];
        }
        offset += take;
    }
}

fn chacha20_block(key: &[u8; KEY_BYTES], nonce: &[u8; NONCE_BYTES], counter: u32) -> [u8; 64] {
    let constants = [
        0x6170_7865u32,
        0x3320_646eu32,
        0x7962_2d32u32,
        0x6b20_6574u32,
    ];

    let mut state = [0u32; 16];
    state[0..4].copy_from_slice(&constants);

    for i in 0..8 {
        state[4 + i] = load_u32_le(&key[i * 4..i * 4 + 4]);
    }

    state[12] = counter;
    state[13] = load_u32_le(&nonce[0..4]);
    state[14] = load_u32_le(&nonce[4..8]);
    state[15] = load_u32_le(&nonce[8..12]);

    let mut working = state;
    for _ in 0..10 {
        quarter_round(&mut working, 0, 4, 8, 12);
        quarter_round(&mut working, 1, 5, 9, 13);
        quarter_round(&mut working, 2, 6, 10, 14);
        quarter_round(&mut working, 3, 7, 11, 15);

        quarter_round(&mut working, 0, 5, 10, 15);
        quarter_round(&mut working, 1, 6, 11, 12);
        quarter_round(&mut working, 2, 7, 8, 13);
        quarter_round(&mut working, 3, 4, 9, 14);
    }

    for i in 0..16 {
        working[i] = working[i].wrapping_add(state[i]);
    }

    let mut out = [0u8; 64];
    for (i, word) in working.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

#[inline(always)]
fn quarter_round(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(16);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(12);

    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(8);

    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(7);
}

#[inline(always)]
fn load_u32_le(bytes: &[u8]) -> u32 {
    (bytes[0] as u32)
        | ((bytes[1] as u32) << 8)
        | ((bytes[2] as u32) << 16)
        | ((bytes[3] as u32) << 24)
}
