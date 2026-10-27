// Typed boundary between CSE Storage4096 and physical replicated I/O.
// This module deliberately contains no cipher or key derivation.

use super::block_device::BlockDevice;
use super::physical_rw_queue::{DataType, PhysicalRwQueue, PhysicalRwRequest, PlacementCondition};
use super::replica_3n::{Replica3nLocation, Replica3nReadError};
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
    /// Only a trusted CSE provider should call this constructor.
    pub fn from_cse_bytes(bytes: &[u8]) -> Result<Self, CseStorageError> {
        bytes
            .try_into()
            .map(Self)
            .map_err(|_| CseStorageError::InvalidLength)
    }
    pub fn as_bytes(&self) -> &[u8; STORAGE4096_BYTES] {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageEffectiveMkBindingV1 {
    pub data_id: u64,
    pub generation: u64,
    pub lba: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CseStorageError {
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
    pub fn enqueue_write<P: CseStorageProvider>(
        provider: &mut P,
        queue: &mut PhysicalRwQueue,
        request_id: u64,
        issuer_id: u32,
        binding: StorageEffectiveMkBindingV1,
        plain: Storage4096PlainBlock,
    ) -> Result<(), CseStorageError> {
        let encoded = provider.encode_storage4096(plain, binding)?;
        queue
            .enqueue_encoded(
                request_id,
                issuer_id,
                DataType::UserData,
                binding.lba,
                encoded,
            )
            .map_err(|_| CseStorageError::QueueRejected)
    }

    pub fn read_decode<P: CseStorageProvider, D0: BlockDevice, D1: BlockDevice, D2: BlockDevice>(
        provider: &mut P,
        binding: StorageEffectiveMkBindingV1,
        output: &mut [u8],
        replicas: (
            (Replica3nLocation, &mut D0, u64),
            (Replica3nLocation, &mut D1, u64),
            (Replica3nLocation, &mut D2, u64),
        ),
    ) -> Result<(), CseStorageError> {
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
    pub fn enqueue_encoded(
        &mut self,
        request_id: u64,
        issuer_id: u32,
        data_type: DataType,
        lba: u64,
        encoded: Storage4096EncodedBlock,
    ) -> Result<(), &'static str> {
        self.enqueue(PhysicalRwRequest {
            request_id,
            data_type,
            issuer_id,
            placement: PlacementCondition::Replicated,
            payload: Vec::from(encoded.as_bytes()),
            lba,
            completed: false,
            state: super::physical_rw_queue::QueueState::Queued,
            failure: None,
            failure_replica: None,
            failure_stage: None,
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
