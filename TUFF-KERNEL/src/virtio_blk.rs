
/// 仮想環境 (QEMU VirtIO) における物理ディスク制御のスタブ
pub struct VirtioBlk {
    id_reg: u64,
}

impl VirtioBlk {
    pub const fn new(id_reg: u64) -> Self {
        Self { id_reg }
    }

    /// ディスクへの「移住（インストール）」をシミュレート (スタブ)
    pub fn perform_installation(&self) {
        serial_println!("TUFF-COMMANDER [DISK-STUB]: VirtIO Block Device 0x{:x} installation is disabled/stubbed.", self.id_reg);
    }
}
