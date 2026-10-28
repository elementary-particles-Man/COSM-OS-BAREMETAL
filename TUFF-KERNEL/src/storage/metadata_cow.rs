use super::block_device::BlockDevice;
use super::fmc_format::{FmcControlSnapshot, FmcError, FMC_BYTES};
use super::metadata_store::ThreeReplicaMetadataStore;
use super::replica_3n::{Replica3nError, Replica3nReadError};
use super::tod::{FmcLocator, TodDirectory, TodError};

pub const FMC_ARENA_LBA: u64 = 16_384;
pub const TOD_ARENA_LBA: u64 = 65_536;

pub struct PhysicalMetadataCow<D0, D1, D2> {
    pub store: ThreeReplicaMetadataStore<D0, D1, D2>,
}

impl<D0: BlockDevice, D1: BlockDevice, D2: BlockDevice> PhysicalMetadataCow<D0, D1, D2> {
    pub fn write_fmc(
        &mut self,
        locator: FmcLocator,
        snapshot: &FmcControlSnapshot,
    ) -> Result<(), MetadataCowError> {
        let bytes = snapshot.encode().map_err(MetadataCowError::Fmc)?;
        self.store
            .write_record(locator.lba, &bytes)
            .map_err(MetadataCowError::Replica)
    }

    pub fn read_fmc(
        &mut self,
        locator: FmcLocator,
    ) -> Result<FmcControlSnapshot, MetadataCowError> {
        let mut bytes = [0u8; FMC_BYTES];
        self.store
            .read_record(locator.lba, &mut bytes)
            .map_err(MetadataCowError::Read)?;
        FmcControlSnapshot::decode(&bytes).map_err(MetadataCowError::Fmc)
    }

    pub fn write_tod(
        &mut self,
        lba: u64,
        directory: &TodDirectory,
    ) -> Result<(), MetadataCowError> {
        let bytes = directory.encode_page().map_err(MetadataCowError::Tod)?;
        self.store
            .write_record(lba, &bytes)
            .map_err(MetadataCowError::Replica)
    }

    pub fn read_tod(&mut self, lba: u64) -> Result<TodDirectory, MetadataCowError> {
        let mut bytes = [0u8; FMC_BYTES];
        self.store
            .read_record(lba, &mut bytes)
            .map_err(MetadataCowError::Read)?;
        TodDirectory::decode_page(&bytes).map_err(MetadataCowError::Tod)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataCowError {
    Fmc(FmcError),
    Tod(TodError),
    Replica(Replica3nError),
    Read(Replica3nReadError),
}
