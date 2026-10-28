use super::data_id_allocator::{FrontierPersistence, FrontierRecord, FrontierState};
use super::genesis_identity::{DataId, FsUuid};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrontierJournalRecord {
    pub fs_uuid: FsUuid,
    pub sequence: u64,
    pub next: DataId,
    pub previous_digest: [u8; 32],
    pub record_digest: [u8; 32],
}

pub trait TrustedHighWaterWitness {
    fn high_water(&mut self, fs_uuid: FsUuid) -> Result<DataId, ()>;
}

pub struct WitnessedFrontier<B, W> {
    pub backend: B,
    pub witness: W,
    pub fs_uuid: FsUuid,
}
impl<B: FrontierPersistence, W: TrustedHighWaterWitness> FrontierPersistence
    for WitnessedFrontier<B, W>
{
    fn load_frontier(&mut self) -> Result<FrontierRecord, ()> {
        let local = self.backend.load_frontier()?;
        let high = self.witness.high_water(self.fs_uuid)?;
        if local.next < high {
            return Ok(FrontierRecord {
                next: local.next,
                state: FrontierState::Unknown,
                recovered_from_old_snapshot: false,
            });
        }
        Ok(local)
    }
    fn persist_frontier(&mut self, next: DataId) -> Result<(), ()> {
        self.backend.persist_frontier(next)
    }
}
