use crate::simd::dispatch::find_first_free_2bit_record;

#[derive(Debug, Clone)]
pub struct DbChunk {
    pub hw_id: u64,
    pub db_id: u64,
    pub bitmap: [u64; 16], // 16 * 64 bits = 1024 bits = 512 records (2 bits each)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DbRecordState {
    Free = 0b00,
    Staged = 0b01,
    Committed = 0b10,
    BadReserved = 0b11,
}

impl DbChunk {
    pub fn new(hw_id: u64, db_id: u64) -> Self {
        Self {
            hw_id,
            db_id,
            bitmap: [0; 16],
        }
    }

    pub fn allocate_record(&mut self) -> Result<usize, &'static str> {
        if let Some(idx) = find_first_free_2bit_record(&self.bitmap) {
            self.set_record_state(idx, DbRecordState::Staged);
            Ok(idx)
        } else {
            Err("No free record slots available in DbChunk")
        }
    }

    pub fn set_record_state(&mut self, record_idx: usize, state: DbRecordState) {
        let word_idx = record_idx / 32;
        let r_idx = record_idx % 32;
        if word_idx < self.bitmap.len() {
            let shift = r_idx * 2;
            let mask = !(0b11 << shift);
            self.bitmap[word_idx] = (self.bitmap[word_idx] & mask) | ((state as u64) << shift);
        }
    }

    pub fn get_record_state(&self, record_idx: usize) -> Option<DbRecordState> {
        let word_idx = record_idx / 32;
        let r_idx = record_idx % 32;
        if word_idx < self.bitmap.len() {
            let shift = r_idx * 2;
            let state_bits = (self.bitmap[word_idx] >> shift) & 0b11;
            match state_bits {
                0b00 => Some(DbRecordState::Free),
                0b01 => Some(DbRecordState::Staged),
                0b10 => Some(DbRecordState::Committed),
                0b11 => Some(DbRecordState::BadReserved),
                _ => unreachable!(),
            }
        } else {
            None
        }
    }
}
