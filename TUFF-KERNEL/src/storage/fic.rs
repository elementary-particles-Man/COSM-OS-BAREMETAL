#[derive(Debug, Clone)]
pub struct FileIntegrityCommitment {
    pub file_id: u64,
    pub data_checksum: u32,
    pub metadata_committed: bool,
}

impl FileIntegrityCommitment {
    pub fn new(file_id: u64, data_checksum: u32) -> Self {
        Self {
            file_id,
            data_checksum,
            metadata_committed: false,
        }
    }

    pub fn commit_metadata(&mut self) -> Result<(), &'static str> {
        self.metadata_committed = true;
        serial_println!(
            "TUFF-STORAGE [FIC]: Committed metadata for File {}",
            self.file_id
        );
        Ok(())
    }
}
