#[derive(Debug, PartialEq, Eq)]
pub struct PcieScanBoundary {
    pub enabled: bool,
    pub allow_mmio_mapping: bool,
}

impl PcieScanBoundary {
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            allow_mmio_mapping: false,
        }
    }
}
