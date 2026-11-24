// Typed boundary between CSE Storage4096 and physical replicated I/O.
// Enforces inherited USB key authentication authority prior to any crypto or media access.

use super::block_device::BlockIoDevice;
use super::physical_rw_queue::{DataType, PhysicalRwQueue, PhysicalRwRequest, PlacementCondition};
use super::replica_3n::{Replica3nLocation, Replica3nReadError};
use crate::security::storage_authority::{StorageAuthorityError, AuthenticatedStorageContext};
use alloc::vec::Vec;

pub const STORAGE4096_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Storage4096PlainBlock([u8; STORAGE4096_BYTES]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Storage4096EncodedBlock([u8; STORAGE4096_BYTES]);

impl Storage4096PlainBlock {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CseStorageError> {
        bytes
            .try_into()
            .map(Self)
            .map_err(|_| CseStorageError::InvalidLength)
    }
    pub fn as_bytes(&self) -> &[u8; STORAGE4096_BYTES] {
        &self.0
    }
}

impl Storage4096EncodedBlock {
    /// Only a validated CSE provider under authenticated authority can construct this block.
    pub fn from_cse_bytes(
        auth: &AuthenticatedStorageContext,
        bytes: &[u8],
    ) -> Result<Self, CseStorageError> {
        if !auth.is_armed() {
            return Err(CseStorageError::AuthorityDenied(
                StorageAuthorityError::InertRejection,
            ));
        }
        bytes
            .try_into()
            .map(Self)
            .map_err(|_| CseStorageError::InvalidLength)
    }

    /// Internal/test helper requiring valid slice.
    /// Strictly restricted to test builds to prevent unauthenticated block construction in production.
    #[cfg(test)]
    pub(crate) fn from_raw_bytes(bytes: &[u8]) -> Result<Self, CseStorageError> {
        bytes
            .try_into()
            .map(Self)
            .map_err(|_| CseStorageError::InvalidLength)
    }

    pub fn as_bytes(&self) -> &[u8; STORAGE4096_BYTES] {
        &self.0
    }
}

/// Canonical StorageEffectiveMkBindingV1 contract from tuff-cse-core.
///
/// Encodes canonical LBA into context domain, ensuring cryptographic isolation across
/// logical storage addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageEffectiveMkBindingV1 {
    pub catalog_version: u32,
    pub alg_table_format_version: u16,
    pub organization_identity: [u8; 32],
    pub alg_table_digest: [u8; 32],
    pub lba: u64,
}

impl StorageEffectiveMkBindingV1 {
    pub const DOMAIN: &'static [u8; 33] = b"TUFF-CSE-STORAGE-EFFECTIVE-MK-V1\0";
    pub const VERSION: u16 = 1;
    pub const UNIT_KIND_STORAGE4096: u16 = 2;

    pub fn new(
        catalog_version: u32,
        alg_table_format_version: u16,
        organization_identity: [u8; 32],
        alg_table_digest: [u8; 32],
        lba: u64,
    ) -> Self {
        Self {
            catalog_version,
            alg_table_format_version,
            organization_identity,
            alg_table_digest,
            lba,
        }
    }

    pub fn encode(&self) -> [u8; 119] {
        let mut buf = [0u8; 119];
        buf[0..33].copy_from_slice(Self::DOMAIN);
        buf[33..35].copy_from_slice(&Self::VERSION.to_le_bytes());
        buf[35..37].copy_from_slice(&Self::UNIT_KIND_STORAGE4096.to_le_bytes());
        buf[37..41].copy_from_slice(&self.catalog_version.to_le_bytes());
        buf[41..43].copy_from_slice(&self.alg_table_format_version.to_le_bytes());
        buf[43..75].copy_from_slice(&self.organization_identity);
        buf[75..107].copy_from_slice(&self.alg_table_digest);
        buf[107..115].copy_from_slice(&self.lba.to_le_bytes());
        buf[115..119].copy_from_slice(&32u32.to_le_bytes());
        buf
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CseStorageError {
    AuthorityDenied(StorageAuthorityError),
    CseUnavailable,
    CseEncodeFailed,
    CseDecodeFailed,
    InvalidLength,
    PhysicalReadFailed,
    PhysicalMismatch,
    QueueRejected,
}

pub trait CseStorageProvider {
    fn encode_storage4096(
        &mut self,
        plain: Storage4096PlainBlock,
        binding: StorageEffectiveMkBindingV1,
    ) -> Result<Storage4096EncodedBlock, CseStorageError>;
    fn decode_storage4096(
        &mut self,
        encoded: Storage4096EncodedBlock,
        binding: StorageEffectiveMkBindingV1,
    ) -> Result<Storage4096PlainBlock, CseStorageError>;
}

pub struct CseStorageBridge;

impl CseStorageBridge {
    /// Enqueues an encrypted 4096-byte write to the physical replicated queue.
    ///
    /// Defect D1 Closure:
    /// Requires an explicit `AuthenticatedStorageContext` proven through `CseStorageAuthorityGate`.
    /// Zero provider calls and zero media calls occur if unauthenticated.
    pub fn enqueue_write<P: CseStorageProvider>(
        auth: &AuthenticatedStorageContext,
        provider: &mut P,
        queue: &mut PhysicalRwQueue,
        request_id: u64,
        issuer_id: u32,
        binding: StorageEffectiveMkBindingV1,
        plain: Storage4096PlainBlock,
    ) -> Result<(), CseStorageError> {
        // Assert authority is armed
        if !auth.is_armed() {
            return Err(CseStorageError::AuthorityDenied(StorageAuthorityError::InertRejection));
        }

        let encoded = provider.encode_storage4096(plain, binding)?;
        queue
            .enqueue_encoded(
                auth,
                request_id,
                issuer_id,
                DataType::UserData,
                encoded,
            )
            .map_err(|_| CseStorageError::QueueRejected)
    }

    /// Reads consistent data from 3 replicas and decodes via authenticated CSE provider.
    ///
    /// Defect D1 Closure:
    /// Evaluates `AuthenticatedStorageContext` BEFORE issuing any physical media reads or provider calls.
    pub fn read_decode<P: CseStorageProvider, D0: BlockIoDevice, D1: BlockIoDevice, D2: BlockIoDevice>(
        auth: &AuthenticatedStorageContext,
        provider: &mut P,
        binding: StorageEffectiveMkBindingV1,
        output: &mut [u8],
        replicas: (
            (Replica3nLocation, &mut D0, u64),
            (Replica3nLocation, &mut D1, u64),
            (Replica3nLocation, &mut D2, u64),
        ),
    ) -> Result<(), CseStorageError> {
        // Assert authority is armed BEFORE accessing protected media
        if !auth.is_armed() {
            return Err(CseStorageError::AuthorityDenied(StorageAuthorityError::InertRejection));
        }

        let mut verified = [0u8; STORAGE4096_BYTES];
        super::replica_3n::Replica3nRequest::read_consistent(
            &mut verified,
            replicas.0,
            replicas.1,
            replicas.2,
        )
        .map_err(|error| match error {
            Replica3nReadError::ReplicaMismatch { .. } => CseStorageError::PhysicalMismatch,
            _ => CseStorageError::PhysicalReadFailed,
        })?;
        let plain = provider.decode_storage4096(Storage4096EncodedBlock(verified), binding)?;
        output
            .get_mut(..STORAGE4096_BYTES)
            .ok_or(CseStorageError::InvalidLength)?
            .copy_from_slice(plain.as_bytes());
        Ok(())
    }
}

impl PhysicalRwQueue {
    /// Enqueues pre-encoded block requiring authenticated storage authority.
    pub fn enqueue_encoded(
        &mut self,
        auth: &AuthenticatedStorageContext,
        request_id: u64,
        issuer_id: u32,
        data_type: DataType,
        encoded: Storage4096EncodedBlock,
    ) -> Result<(), &'static str> {
        if !auth.is_armed() {
            return Err("unauthenticated storage context cannot enqueue replicated request");
        }
        self.enqueue(PhysicalRwRequest {
            request_id,
            data_type,
            issuer_id,
            placement: PlacementCondition::Replicated,
            payload: Vec::from(encoded.as_bytes()),
            completed: false,
        })
    }
}

pub struct UnavailableCseProvider;
impl CseStorageProvider for UnavailableCseProvider {
    fn encode_storage4096(
        &mut self,
        _: Storage4096PlainBlock,
        _: StorageEffectiveMkBindingV1,
    ) -> Result<Storage4096EncodedBlock, CseStorageError> {
        Err(CseStorageError::CseUnavailable)
    }
    fn decode_storage4096(
        &mut self,
        _: Storage4096EncodedBlock,
        _: StorageEffectiveMkBindingV1,
    ) -> Result<Storage4096PlainBlock, CseStorageError> {
        Err(CseStorageError::CseUnavailable)
    }
}
