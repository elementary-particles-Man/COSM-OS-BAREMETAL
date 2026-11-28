#[derive(Debug, PartialEq, Eq)]
pub struct PcieScanBoundary {
    pub enabled: bool,
    pub allow_mmio_mapping: bool,
}

#[cfg(any(
    feature = "storage-qemu-probe",
    feature = "storage-qemu-3n-probe",
    feature = "storage-qemu-3n-verify-probe",
    feature = "storage-qemu-3n-4096-probe",
    feature = "storage-qemu-3n-4096-verify-probe",
    feature = "storage-qemu-3n-queue-probe",
    feature = "storage-qemu-virtio-wrap-probe",
    feature = "storage-qemu-ssdg-probe",
    feature = "storage-qemu-r07-frontier-witness",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n",
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe"
))]
pub fn find_legacy_virtio_block() -> Result<(u16, u16), &'static str> {
    for bus in 0..=255u16 {
        for slot in 0..32u16 {
            let address = 0x8000_0000u32 | ((bus as u32) << 16) | ((slot as u32) << 11);
            unsafe {
                let vendor_device = pci_config_read(address);
                if vendor_device == 0x1001_1AF4 {
                    return Ok((bus, slot));
                }
            }
        }
    }
    Err("legacy VirtIO block device not found")
}

#[cfg(any(
    feature = "storage-qemu-3n-probe",
    feature = "storage-qemu-3n-verify-probe",
    feature = "storage-qemu-3n-4096-probe",
    feature = "storage-qemu-3n-4096-verify-probe",
    feature = "storage-qemu-3n-queue-probe",
    feature = "storage-qemu-virtio-wrap-probe",
    feature = "storage-qemu-ssdg-probe",
    feature = "storage-qemu-r07-frontier-witness",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n",
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe"
))]
pub fn find_legacy_virtio_blocks() -> Result<[(u16, u16); 3], &'static str> {
    let mut found = [(0u16, 0u16); 3];
    let mut count = 0usize;
    for bus in 0..=255u16 {
        for slot in 0..32u16 {
            let address = 0x8000_0000u32 | ((bus as u32) << 16) | ((slot as u32) << 11);
            unsafe {
                let vendor_device = pci_config_read(address);
                if vendor_device as u16 == 0xFFFF {
                    continue;
                }
                if vendor_device == 0x1001_1AF4 {
                    if count < found.len() {
                        found[count] = (bus, slot);
                        count += 1;
                    }
                }
            }
        }
    }
    if count == 3 {
        Ok(found)
    } else {
        Err("three legacy VirtIO block devices not found")
    }
}

#[cfg(any(
    feature = "storage-qemu-r07-frontier-witness",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n"
))]
pub fn find_legacy_virtio_blocks_4() -> Result<[(u16, u16); 4], &'static str> {
    let mut found = [(0u16, 0u16); 4];
    let mut count = 0usize;
    for bus in 0..=255u16 {
        for slot in 0..32u16 {
            let address = 0x8000_0000u32 | ((bus as u32) << 16) | ((slot as u32) << 11);
            unsafe {
                let vendor_device = pci_config_read(address);
                if vendor_device == 0x1001_1AF4 && count < found.len() {
                    found[count] = (bus, slot);
                    count += 1;
                }
            }
        }
    }
    if count == 4 {
        Ok(found)
    } else {
        Err("four legacy VirtIO block devices not found")
    }
}

#[cfg(any(
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control"
))]
pub fn find_legacy_virtio_blocks_7() -> Result<[(u16, u16); 7], &'static str> {
    let mut found = [(0u16, 0u16); 7];
    let mut count = 0usize;
    for bus in 0..=255u16 {
        for slot in 0..32u16 {
            let address = 0x8000_0000u32 | ((bus as u32) << 16) | ((slot as u32) << 11);
            unsafe {
                if pci_config_read(address) == 0x1001_1AF4 && count < found.len() {
                    found[count] = (bus, slot);
                    count += 1;
                }
            }
        }
    }
    if count == 7 {
        Ok(found)
    } else {
        Err("seven legacy VirtIO block devices not found")
    }
}

#[cfg(any(
    feature = "storage-qemu-probe",
    feature = "storage-qemu-3n-probe",
    feature = "storage-qemu-3n-verify-probe",
    feature = "storage-qemu-3n-4096-probe",
    feature = "storage-qemu-3n-4096-verify-probe",
    feature = "storage-qemu-3n-queue-probe",
    feature = "storage-qemu-virtio-wrap-probe",
    feature = "storage-qemu-ssdg-probe",
    feature = "storage-qemu-r07-frontier-witness",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n",
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe"
))]
unsafe fn pci_config_read(address: u32) -> u32 {
    core::arch::asm!("out dx, eax", in("dx") 0xCF8u16, in("eax") address, options(nostack, nomem));
    let value: u32;
    core::arch::asm!("in eax, dx", in("dx") 0xCFCu16, out("eax") value, options(nostack, nomem));
    value
}

#[cfg(any(
    feature = "storage-qemu-probe",
    feature = "storage-qemu-3n-probe",
    feature = "storage-qemu-3n-verify-probe",
    feature = "storage-qemu-3n-4096-probe",
    feature = "storage-qemu-3n-4096-verify-probe",
    feature = "storage-qemu-3n-queue-probe",
    feature = "storage-qemu-virtio-wrap-probe",
    feature = "storage-qemu-ssdg-probe",
    feature = "storage-qemu-r07-frontier-witness",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n",
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe"
))]
pub unsafe fn config_read(bus: u16, slot: u16, offset: u8) -> u32 {
    pci_config_read(
        0x8000_0000 | ((bus as u32) << 16) | ((slot as u32) << 11) | (u32::from(offset) & 0xFC),
    )
}

#[cfg(any(
    feature = "storage-qemu-probe",
    feature = "storage-qemu-3n-probe",
    feature = "storage-qemu-3n-verify-probe",
    feature = "storage-qemu-3n-4096-probe",
    feature = "storage-qemu-3n-4096-verify-probe",
    feature = "storage-qemu-3n-queue-probe",
    feature = "storage-qemu-virtio-wrap-probe",
    feature = "storage-qemu-ssdg-probe",
    feature = "storage-qemu-r07-frontier-witness",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n",
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe"
))]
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
