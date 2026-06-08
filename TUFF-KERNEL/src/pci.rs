use crate::virtio_blk::VirtioBlk;
use core::arch::asm;

pub unsafe fn read_pci_config(bus: u8, slot: u8, func: u8, offset: u8) -> u32 {
    let address = 0x80000000
        | ((bus as u32) << 16)
        | ((slot as u32) << 11)
        | ((func as u32) << 8)
        | (offset as u32 & 0xFC);
    asm!("out dx, eax", in("dx") 0xCF8_u16, in("eax") address);
    let mut data: u32;
    asm!("in eax, dx", out("eax") data, in("dx") 0xCFC_u16);
    data
}

pub fn scan_pci_bus() -> (Option<u64>, Option<VirtioBlk>) {
    serial_println!("TUFF-COMMANDER [PCI-01]: Scanning PCIe Bus via Port I/O 0xCF8/0xCFC...");
    let mut gpu_mmio_base: Option<u64> = None;
    let mut storage_device: Option<VirtioBlk> = None;

    for bus in 0..=255 {
        for slot in 0..=31 {
            let vendor_id = unsafe { read_pci_config(bus, slot, 0, 0) & 0xFFFF };
            if vendor_id == 0xFFFF {
                continue;
            }
            for func in 0..=7 {
                let id_reg = unsafe { read_pci_config(bus, slot, func, 0) };
                if (id_reg & 0xFFFF) == 0xFFFF {
                    continue;
                }
                let class_reg = unsafe { read_pci_config(bus, slot, func, 0x08) };
                let class = (class_reg >> 24) & 0xFF;

                // 0x03 = Display Controller (GPU)
                if class == 0x03 {
                    let bar0 = unsafe { read_pci_config(bus, slot, func, 0x10) };
                    let base = (bar0 as u64) & !0xF;
                    serial_println!(
                        "=> Found GPU: Vendor 0x{:04x}, Device 0x{:04x} at BAR0 0x{:x}",
                        id_reg & 0xFFFF,
                        id_reg >> 16,
                        base
                    );
                    gpu_mmio_base = Some(base);
                    // unsafe { crate::gpu::test_draw(base); } // Removed to prevent raw BAR0 misuse
                }

                // VirtIO (QEMU Storage)
                if (id_reg & 0xFFFF) == 0x1AF4 {
                    let base = unsafe { read_pci_config(bus, slot, func, 0x10) as u64 & !0xF };
                    serial_println!("=> Found VirtIO Block Device at BAR0 0x{:x}", base);
                    storage_device = Some(VirtioBlk::new(id_reg as u64));
                }
            }
        }
    }

    (gpu_mmio_base, storage_device)
}
