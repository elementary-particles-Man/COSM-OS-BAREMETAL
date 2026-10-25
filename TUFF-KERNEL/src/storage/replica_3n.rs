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
