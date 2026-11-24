use super::block_device::BlockIoDevice;
use super::physical_rw_queue::PhysicalIoError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replica3nState {
    Queued,
    InFlight,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replica3nStage {
    Write,
    Flush,
    Readback,
    Compare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Replica3nError {
    pub replica: u8,
    pub stage: Replica3nStage,
    pub io_error: PhysicalIoError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replica3nReadError {
    ReplicaMismatch { replica: u8 },
    ReplicaUnavailable { replica: u8 },
    ReplicaIoFailure { replica: u8, error: PhysicalIoError },
    InvalidBuffer,
    DuplicateDevice { replica: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Replica3nLocation {
    pub bus: u16,
    pub slot: u16,
    pub device_id: u32,
}

impl Replica3nLocation {
    pub const fn new(bus: u16, slot: u16) -> Self {
        Self {
            bus,
            slot,
            device_id: ((bus as u32) << 16) | (slot as u32),
        }
    }

    pub const fn with_device_id(bus: u16, slot: u16, device_id: u32) -> Self {
        Self {
            bus,
            slot,
            device_id,
        }
    }

    /// Checks whether two locations refer to the same physical or virtual device.
    /// Rejects if either bus/slot OR device_id match, preventing caller-declared alias bypass.
    pub const fn is_aliased_with(&self, other: &Self) -> bool {
        (self.bus == other.bus && self.slot == other.slot) || (self.device_id == other.device_id)
    }
}

pub struct Replica3nRequest {
    pub state: Replica3nState,
    pub failure: Option<Replica3nError>,
}

impl Replica3nRequest {
    pub const fn new() -> Self {
        Self {
            state: Replica3nState::Queued,
            failure: None,
        }
    }

    /// Verifies 3N physical replica write-flush-readback integrity:
    /// Requires 3 distinct replica locations. If any replica locations are identical,
    /// duplicate device rejection occurs.
    ///
    /// Executes all 3 replicas independently:
    /// For each replica (0, 1, 2):
    /// 1. Write payload to target lba.
    /// 2. Flush device.
    /// 3. Readback from target lba.
    /// 4. Compare readback against payload.
    ///
    /// Requires 3/3 successful replica executions. If any replica fails (0/3, 1/3, 2/3),
    /// the request transitions to Failed and returns Replica3nError.
    pub fn verify<D0: BlockIoDevice, D1: BlockIoDevice, D2: BlockIoDevice>(
        &mut self,
        payload: &[u8],
        replica0: (Replica3nLocation, &mut D0, u64),
        replica1: (Replica3nLocation, &mut D1, u64),
        replica2: (Replica3nLocation, &mut D2, u64),
    ) -> Result<(), Replica3nError> {
        if self.state != Replica3nState::Queued {
            return Err(Replica3nError {
                replica: 0,
                stage: Replica3nStage::Write,
                io_error: PhysicalIoError::InvalidRequest,
            });
        }

        // Validate distinct physical replica locations (no duplicate or aliased targets)
        if replica0.0.is_aliased_with(&replica1.0) {
            let err = Replica3nError {
                replica: 1,
                stage: Replica3nStage::Write,
                io_error: PhysicalIoError::DuplicateDevice { replica: 1 },
            };
            self.failure = Some(err);
            self.state = Replica3nState::Failed;
            return Err(err);
        }
        if replica0.0.is_aliased_with(&replica2.0) {
            let err = Replica3nError {
                replica: 2,
                stage: Replica3nStage::Write,
                io_error: PhysicalIoError::DuplicateDevice { replica: 2 },
            };
            self.failure = Some(err);
            self.state = Replica3nState::Failed;
            return Err(err);
        }
        if replica1.0.is_aliased_with(&replica2.0) {
            let err = Replica3nError {
                replica: 2,
                stage: Replica3nStage::Write,
                io_error: PhysicalIoError::DuplicateDevice { replica: 2 },
            };
            self.failure = Some(err);
            self.state = Replica3nState::Failed;
            return Err(err);
        }

        self.state = Replica3nState::InFlight;

        // Execute Replica 0
        if let Err(err) = Self::run_replica(0, payload, replica0.1, replica0.2) {
            self.failure = Some(err);
            self.state = Replica3nState::Failed;
            return Err(err);
        }

        // Execute Replica 1
        if let Err(err) = Self::run_replica(1, payload, replica1.1, replica1.2) {
            self.failure = Some(err);
            self.state = Replica3nState::Failed;
            return Err(err);
        }

        // Execute Replica 2
        if let Err(err) = Self::run_replica(2, payload, replica2.1, replica2.2) {
            self.failure = Some(err);
            self.state = Replica3nState::Failed;
            return Err(err);
        }

        self.state = Replica3nState::Completed;
        Ok(())
    }

    pub fn read_consistent<D0: BlockIoDevice, D1: BlockIoDevice, D2: BlockIoDevice>(
        output: &mut [u8],
        replica0: (Replica3nLocation, &mut D0, u64),
        replica1: (Replica3nLocation, &mut D1, u64),
        replica2: (Replica3nLocation, &mut D2, u64),
    ) -> Result<(), Replica3nReadError> {
        if output.len() != 512 && output.len() != 4096 {
            return Err(Replica3nReadError::InvalidBuffer);
        }
        if replica0.0.is_aliased_with(&replica1.0) {
            return Err(Replica3nReadError::DuplicateDevice { replica: 1 });
        }
        if replica0.0.is_aliased_with(&replica2.0) {
            return Err(Replica3nReadError::DuplicateDevice { replica: 2 });
        }
        if replica1.0.is_aliased_with(&replica2.0) {
            return Err(Replica3nReadError::DuplicateDevice { replica: 2 });
        }

        let mut read0 = alloc::vec![0u8; output.len()];
        let mut read1 = alloc::vec![0u8; output.len()];
        let mut read2 = alloc::vec![0u8; output.len()];

        let count0 = replica0
            .1
            .read_blocks(replica0.2, &mut read0)
            .map_err(|error| Replica3nReadError::ReplicaIoFailure { replica: 0, error })?;
        if count0 != output.len() {
            return Err(Replica3nReadError::ReplicaIoFailure {
                replica: 0,
                error: PhysicalIoError::ReadbackFailed,
            });
        }

        let count1 = replica1
            .1
            .read_blocks(replica1.2, &mut read1)
            .map_err(|error| Replica3nReadError::ReplicaIoFailure { replica: 1, error })?;
        if count1 != output.len() {
            return Err(Replica3nReadError::ReplicaIoFailure {
                replica: 1,
                error: PhysicalIoError::ReadbackFailed,
            });
        }

        let count2 = replica2
            .1
            .read_blocks(replica2.2, &mut read2)
            .map_err(|error| Replica3nReadError::ReplicaIoFailure { replica: 2, error })?;
        if count2 != output.len() {
            return Err(Replica3nReadError::ReplicaIoFailure {
                replica: 2,
                error: PhysicalIoError::ReadbackFailed,
            });
        }

        if read0 != read1 {
            return Err(Replica3nReadError::ReplicaMismatch { replica: 1 });
        }
        if read0 != read2 {
            return Err(Replica3nReadError::ReplicaMismatch { replica: 2 });
        }
        output.copy_from_slice(&read0);
        Ok(())
    }

    fn run_replica<D: BlockIoDevice>(
        replica: u8,
        payload: &[u8],
        device: &mut D,
        lba: u64,
    ) -> Result<(), Replica3nError> {
        let written = device.write_blocks(lba, payload).map_err(|io_error| Replica3nError {
            replica,
            stage: Replica3nStage::Write,
            io_error,
        })?;
        if written != payload.len() {
            return Err(Replica3nError {
                replica,
                stage: Replica3nStage::Write,
                io_error: PhysicalIoError::PartialWrite {
                    written,
                    expected: payload.len(),
                },
            });
        }

        device.flush_device().map_err(|io_error| Replica3nError {
            replica,
            stage: Replica3nStage::Flush,
            io_error,
        })?;

        let mut readback = alloc::vec![0u8; payload.len()];
        let read_count = device
            .read_blocks(lba, &mut readback)
            .map_err(|io_error| Replica3nError {
                replica,
                stage: Replica3nStage::Readback,
                io_error,
            })?;
        if read_count != payload.len() {
            return Err(Replica3nError {
                replica,
                stage: Replica3nStage::Readback,
                io_error: PhysicalIoError::ReadbackFailed,
            });
        }

        if readback != payload {
            return Err(Replica3nError {
                replica,
                stage: Replica3nStage::Compare,
                io_error: PhysicalIoError::ReadbackByteMismatch,
            });
        }
        Ok(())
    }
}
