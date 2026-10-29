use super::block_device::BlockDevice;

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
    pub reason: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replica3nReadError {
    ReplicaMismatch { replica: u8 },
    ReplicaUnavailable { replica: u8 },
    ReplicaIoFailure { replica: u8, reason: &'static str },
    InvalidBuffer,
    DuplicateDevice { replica: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Replica3nLocation {
    pub bus: u16,
    pub slot: u16,
}

impl Replica3nLocation {
    pub const fn new(bus: u16, slot: u16) -> Self {
        Self { bus, slot }
    }
}

pub struct Replica3nRequest {
    pub state: Replica3nState,
    pub failure: Option<Replica3nError>,
}

impl Replica3nRequest {
    pub fn read_consistent<D0: BlockDevice, D1: BlockDevice, D2: BlockDevice>(
        output: &mut [u8],
        replica0: (Replica3nLocation, &mut D0, u64),
        replica1: (Replica3nLocation, &mut D1, u64),
        replica2: (Replica3nLocation, &mut D2, u64),
    ) -> Result<(), Replica3nReadError> {
        if output.len() != 512 && output.len() != 4096 {
            return Err(Replica3nReadError::InvalidBuffer);
        }
        if replica0.0 == replica1.0 {
            return Err(Replica3nReadError::DuplicateDevice { replica: 1 });
        }
        if replica0.0 == replica2.0 {
            return Err(Replica3nReadError::DuplicateDevice { replica: 2 });
        }
        if replica1.0 == replica2.0 {
            return Err(Replica3nReadError::DuplicateDevice { replica: 2 });
        }
        let mut read0 = alloc::vec![0u8; output.len()];
        let mut read1 = alloc::vec![0u8; output.len()];
        let mut read2 = alloc::vec![0u8; output.len()];
        replica0
            .1
            .read_blocks(replica0.2, &mut read0)
            .map_err(|reason| Replica3nReadError::ReplicaIoFailure { replica: 0, reason })?;
        replica1
            .1
            .read_blocks(replica1.2, &mut read1)
            .map_err(|reason| Replica3nReadError::ReplicaIoFailure { replica: 1, reason })?;
        replica2
            .1
            .read_blocks(replica2.2, &mut read2)
            .map_err(|reason| Replica3nReadError::ReplicaIoFailure { replica: 2, reason })?;
        if read0 != read1 {
            return Err(Replica3nReadError::ReplicaMismatch { replica: 1 });
        }
        if read0 != read2 {
            return Err(Replica3nReadError::ReplicaMismatch { replica: 2 });
        }
        output.copy_from_slice(&read0);
        Ok(())
    }

    pub const fn new() -> Self {
        Self {
            state: Replica3nState::Queued,
            failure: None,
        }
    }

    pub fn verify<D0: BlockDevice, D1: BlockDevice, D2: BlockDevice>(
        &mut self,
        payload: &[u8],
        replica0: (&mut D0, u64),
        replica1: (&mut D1, u64),
        replica2: (&mut D2, u64),
    ) -> Result<(), Replica3nError> {
        if self.state != Replica3nState::Queued {
            return Err(Replica3nError {
                replica: 0,
                stage: Replica3nStage::Write,
                reason: "3N request is not queued",
            });
        }
        self.state = Replica3nState::InFlight;
        let result = Self::run_replica(0, payload, replica0.0, replica0.1)
            .and_then(|_| Self::run_replica(1, payload, replica1.0, replica1.1))
            .and_then(|_| Self::run_replica(2, payload, replica2.0, replica2.1));
        match result {
            Ok(()) => {
                self.state = Replica3nState::Completed;
                Ok(())
            }
            Err(error) => {
                self.failure = Some(error);
                self.state = Replica3nState::Failed;
                Err(error)
            }
        }
    }

    pub fn verify_replica<D: BlockDevice>(
        &mut self,
        replica: u8,
        payload: &[u8],
        device: &mut D,
        lba: u64,
    ) -> Result<(), Replica3nError> {
        if self.state != Replica3nState::Queued && self.state != Replica3nState::InFlight {
            return Err(Replica3nError {
                replica,
                stage: Replica3nStage::Write,
                reason: "3N request is not active",
            });
        }
        self.state = Replica3nState::InFlight;
        Self::run_replica(replica, payload, device, lba)
    }

    pub fn verify_read<D0: BlockDevice, D1: BlockDevice, D2: BlockDevice>(
        payload: &[u8],
        output: &mut [u8],
        replica0: (Replica3nLocation, &mut D0, u64),
        replica1: (Replica3nLocation, &mut D1, u64),
        replica2: (Replica3nLocation, &mut D2, u64),
    ) -> Result<(), Replica3nReadError> {
        if (payload.len() != 512 && payload.len() != 4096) || output.len() != payload.len() {
            return Err(Replica3nReadError::InvalidBuffer);
        }
        if replica0.0 == replica1.0 {
            return Err(Replica3nReadError::DuplicateDevice { replica: 1 });
        }
        if replica0.0 == replica2.0 {
            return Err(Replica3nReadError::DuplicateDevice { replica: 2 });
        }
        if replica1.0 == replica2.0 {
            return Err(Replica3nReadError::DuplicateDevice { replica: 2 });
        }

        let mut read0 = alloc::vec![0u8; payload.len()];
        let mut read1 = alloc::vec![0u8; payload.len()];
        let mut read2 = alloc::vec![0u8; payload.len()];
        replica0
            .1
            .read_blocks(replica0.2, &mut read0)
            .map_err(|reason| Replica3nReadError::ReplicaIoFailure { replica: 0, reason })?;
        replica1
            .1
            .read_blocks(replica1.2, &mut read1)
            .map_err(|reason| Replica3nReadError::ReplicaIoFailure { replica: 1, reason })?;
        replica2
            .1
            .read_blocks(replica2.2, &mut read2)
            .map_err(|reason| Replica3nReadError::ReplicaIoFailure { replica: 2, reason })?;

        if read0 != read1 {
            return Err(Replica3nReadError::ReplicaMismatch { replica: 1 });
        }
        if read0 != read2 {
            return Err(Replica3nReadError::ReplicaMismatch { replica: 2 });
        }
        if read0 != payload {
            return Err(Replica3nReadError::ReplicaMismatch { replica: 0 });
        }
        output.copy_from_slice(&read0);
        Ok(())
    }

    fn run_replica<D: BlockDevice>(
        replica: u8,
        payload: &[u8],
        device: &mut D,
        lba: u64,
    ) -> Result<(), Replica3nError> {
        device
            .write_blocks(lba, payload)
            .map_err(|reason| Replica3nError {
                replica,
                stage: Replica3nStage::Write,
                reason,
            })?;
        device.flush().map_err(|reason| Replica3nError {
            replica,
            stage: Replica3nStage::Flush,
            reason,
        })?;
        let mut readback = alloc::vec![0u8; payload.len()];
        device
            .read_blocks(lba, &mut readback)
            .map_err(|reason| Replica3nError {
                replica,
                stage: Replica3nStage::Readback,
                reason,
            })?;
        if readback != payload {
            return Err(Replica3nError {
                replica,
                stage: Replica3nStage::Compare,
                reason: "readback mismatch",
            });
        }
        Ok(())
    }
}
