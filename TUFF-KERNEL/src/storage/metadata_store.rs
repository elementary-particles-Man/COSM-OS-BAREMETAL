use super::block_device::BlockDevice;
use super::replica_3n::{Replica3nError, Replica3nLocation, Replica3nReadError, Replica3nRequest};

pub const METADATA_RECORD_BYTES: usize = 4096;
pub const SECTORS_PER_RECORD: u64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplicaDevices {
    pub first: Replica3nLocation,
    pub second: Replica3nLocation,
    pub third: Replica3nLocation,
}

impl ReplicaDevices {
    pub fn validate(&self) -> Result<(), Replica3nReadError> {
        if self.first == self.second {
            return Err(Replica3nReadError::DuplicateDevice { replica: 1 });
        }
        if self.first == self.third {
            return Err(Replica3nReadError::DuplicateDevice { replica: 2 });
        }
        if self.second == self.third {
            return Err(Replica3nReadError::DuplicateDevice { replica: 2 });
        }
        Ok(())
    }
}

pub struct ThreeReplicaMetadataStore<D0, D1, D2> {
    pub devices: ReplicaDevices,
    pub first: D0,
    pub second: D1,
    pub third: D2,
    replica_hook: Option<fn(u8)>,
}

impl<D0: BlockDevice, D1: BlockDevice, D2: BlockDevice> ThreeReplicaMetadataStore<D0, D1, D2> {
    pub fn new(
        devices: ReplicaDevices,
        first: D0,
        second: D1,
        third: D2,
    ) -> Result<Self, Replica3nReadError> {
        devices.validate()?;
        Ok(Self {
            devices,
            first,
            second,
            third,
            replica_hook: None,
        })
    }

    pub fn set_replica_hook(&mut self, hook: Option<fn(u8)>) {
        self.replica_hook = hook;
    }

    pub fn write_record(
        &mut self,
        lba: u64,
        record: &[u8; METADATA_RECORD_BYTES],
    ) -> Result<(), Replica3nError> {
        if lba.checked_add(SECTORS_PER_RECORD).is_none() {
            return Err(Replica3nError {
                replica: 0,
                stage: super::replica_3n::Replica3nStage::Write,
                reason: "metadata LBA overflow",
            });
        }
        let mut request = Replica3nRequest::new();
        request.verify_replica(0, record, &mut self.first, lba)?;
        if let Some(hook) = self.replica_hook {
            hook(0);
        }
        request.verify_replica(1, record, &mut self.second, lba)?;
        if let Some(hook) = self.replica_hook {
            hook(1);
        }
        request.verify_replica(2, record, &mut self.third, lba)?;
        if let Some(hook) = self.replica_hook {
            hook(2);
        }
        Ok(())
    }

    pub fn read_record(
        &mut self,
        lba: u64,
        output: &mut [u8; METADATA_RECORD_BYTES],
    ) -> Result<(), Replica3nReadError> {
        if lba.checked_add(SECTORS_PER_RECORD).is_none() {
            return Err(Replica3nReadError::ReplicaIoFailure {
                replica: 0,
                reason: "metadata LBA overflow",
            });
        }
        Replica3nRequest::read_consistent(
            output,
            (self.devices.first, &mut self.first, lba),
            (self.devices.second, &mut self.second, lba),
            (self.devices.third, &mut self.third, lba),
        )
    }
}
