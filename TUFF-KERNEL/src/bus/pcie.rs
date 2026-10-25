#[derive(Debug, PartialEq, Eq)]
pub struct PcieScanBoundary {
    pub enabled: bool,
    pub allow_mmio_mapping: bool,
}

#[cfg(feature = "storage-qemu-probe")]
pub fn find_legacy_virtio_block() -> Result<(u16, u16), &'static str> {
    for bus in 0..=255u16 {
        for slot in 0..32u16 {
            let address = 0x8000_0000u32 | ((bus as u32) << 16) | ((slot as u32) << 11);
            unsafe {
                let vendor_device = pci_config_read(address);
                if vendor_device as u16 == 0xFFFF {
                    continue;
                }
                if vendor_device == 0x1001_1AF4 {
                    return Ok((bus, slot));
                }
            }
        }
    }
    Err("legacy VirtIO block device not found")
}

#[cfg(feature = "storage-qemu-probe")]
unsafe fn pci_config_read(address: u32) -> u32 {
    core::arch::asm!("out dx, eax", in("dx") 0xCF8u16, in("eax") address, options(nostack, nomem));
    let value: u32;
    core::arch::asm!("in eax, dx", in("dx") 0xCFCu16, out("eax") value, options(nostack, nomem));
    value
}

#[cfg(feature = "storage-qemu-probe")]
pub unsafe fn config_read(bus: u16, slot: u16, offset: u8) -> u32 {
    pci_config_read(
        0x8000_0000 | ((bus as u32) << 16) | ((slot as u32) << 11) | (u32::from(offset) & 0xFC),
    )
}

#[cfg(feature = "storage-qemu-probe")]
pub unsafe fn config_write(bus: u16, slot: u16, offset: u8, value: u32) {
    let address =
        0x8000_0000 | ((bus as u32) << 16) | ((slot as u32) << 11) | (u32::from(offset) & 0xFC);
    core::arch::asm!("out dx, eax", in("dx") 0xCF8u16, in("eax") address, options(nostack, nomem));
    core::arch::asm!("out dx, eax", in("dx") 0xCFCu16, in("eax") value, options(nostack, nomem));
}

impl PcieScanBoundary {
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            allow_mmio_mapping: false,
        }
    }
}
