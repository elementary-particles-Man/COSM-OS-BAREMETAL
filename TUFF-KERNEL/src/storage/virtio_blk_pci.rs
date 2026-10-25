use super::block_device::{validate_range, BlockDevice};
use crate::bus::pcie;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

const VENDOR: u16 = 0x1AF4;
const DEVICE: u16 = 0x1001;
const QUEUE_SIZE: u16 = 8;
const VIRTIO_BLK_T_IN: u32 = 0;
const VIRTIO_BLK_T_OUT: u32 = 1;
const VIRTIO_BLK_T_FLUSH: u32 = 4;
const VIRTIO_BLK_S_OK: u8 = 0;
const STATUS_ACK: u8 = 1;
const STATUS_DRIVER: u8 = 2;
const STATUS_DRIVER_OK: u8 = 4;
const STATUS_FEATURES_OK: u8 = 8;
const STATUS_FAILED: u8 = 128;

#[repr(C)]
#[derive(Clone, Copy)]
struct Descriptor {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

pub struct VirtioBlkPci {
    bus: u16,
    slot: u16,
    io_base: u16,
    sectors: u64,
    queue_ptr: *mut u8,
}

impl VirtioBlkPci {
    pub unsafe fn probe() -> Result<Self, &'static str> {
        let (bus, slot) = pcie::find_legacy_virtio_block()?;
        let id = pcie::config_read(bus, slot, 0);
        if id as u16 != VENDOR || (id >> 16) as u16 != DEVICE {
            return Err("unsupported PCI device");
        }
        let bar = pcie::config_read(bus, slot, 0x10);
        if bar & 1 == 0 || bar & 0xFFFF_0000 != 0 {
            return Err("VirtIO BAR is not legacy I/O");
        }
        let io_base = (bar & 0xFFFC) as u16;
        let command = pcie::config_read(bus, slot, 4) | 0x5;
        pcie::config_write(bus, slot, 4, command);
        let mut device = Self {
            bus,
            slot,
            io_base,
            sectors: 0,
            queue_ptr: core::ptr::null_mut(),
        };
        Ok(device.initialize()?)
    }

    unsafe fn initialize(&mut self) -> Result<Self, &'static str> {
        out8(self.io_base + 0x12, 0);
        out8(self.io_base + 0x12, STATUS_ACK);
        out8(self.io_base + 0x12, STATUS_ACK | STATUS_DRIVER);
        let device_features = in32(self.io_base);
        let wanted = device_features & (1 << 9);
        out32(self.io_base + 4, wanted);
        out8(
            self.io_base + 0x12,
            STATUS_ACK | STATUS_DRIVER | STATUS_FEATURES_OK,
        );
        if in8(self.io_base + 0x12) & STATUS_FEATURES_OK == 0 {
            return Err("VirtIO feature negotiation failed");
        }
        let capacity =
            (in32(self.io_base + 0x14) as u64) | ((in32(self.io_base + 0x18) as u64) << 32);
        if capacity < 8192 {
            return Err("VirtIO probe disk is too small");
        }
        let queue_phys = crate::memory::frame_allocator::FRAME_ALLOCATOR
            .lock()
            .allocate_contiguous(2)
            .ok_or("VirtIO DMA queue allocation failed")?;
        if queue_phys >= 0x1_0000_0000 {
            return Err("VirtIO DMA queue is above 4GiB");
        }
        let queue_ptr = queue_phys as *mut u8;
        core::ptr::write_bytes(queue_ptr, 0, 8192);
        out16(self.io_base + 0x0E, 0);
        if in16(self.io_base + 0x0C) < QUEUE_SIZE {
            return Err("VirtIO queue is too small");
        }
        out32(self.io_base + 0x08, (queue_phys >> 12) as u32);
        out8(
            self.io_base + 0x12,
            STATUS_ACK | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK,
        );
        self.sectors = capacity;
        Ok(Self {
            bus: self.bus,
            slot: self.slot,
            io_base: self.io_base,
            sectors: self.sectors,
            queue_ptr,
        })
    }

    unsafe fn request(
        &mut self,
        kind: u32,
        lba: u64,
        buffer: Option<(*mut u8, u32)>,
    ) -> Result<(), &'static str> {
        let header = self.queue_ptr as *mut RequestHeader;
        (*header).kind = kind;
        (*header).reserved = 0;
        (*header).sector = lba;
        let desc = self.queue_ptr.add(16) as *mut Descriptor;
        (*desc.add(0)) = Descriptor {
            addr: header as u64,
            len: 16,
            flags: 1,
            next: 1,
        };
        let mut count = 2;
        if let Some((data, len)) = buffer {
            (*desc.add(1)) = Descriptor {
                addr: data as u64,
                len,
                flags: if kind == VIRTIO_BLK_T_IN { 2 } else { 0 },
                next: 2,
            };
            count = 3;
        }
        // Keep the completion byte outside the request header and descriptor table.
        let status = self.queue_ptr.add(192);
        *status = 0xFF;
        (*desc.add(count - 1)) = Descriptor {
            addr: status as u64,
            len: 1,
            flags: 2,
            next: 0,
        };
        let avail = self.queue_ptr.add(128) as *mut u16;
        write_volatile(avail, 0);
        write_volatile(avail.add(1), 1);
        write_volatile(avail.add(2), 0);
        let used = self.queue_ptr.add(4096) as *mut u16;
        write_volatile(used, 0);
        write_volatile(used.add(1), 0);
        fence(Ordering::SeqCst);
        out16(self.io_base + 0x10, 0);
        let used = used as *const u16;
        for _ in 0..1_000_000 {
            if read_volatile(used.add(1)) != 0 {
                break;
            }
        }
        if read_volatile(used.add(1)) == 0 {
            return Err("VirtIO request timeout");
        }
        if read_volatile(status) != VIRTIO_BLK_S_OK {
            return Err("VirtIO request failed");
        }
        Ok(())
    }
}

#[repr(C)]
struct RequestHeader {
    kind: u32,
    reserved: u32,
    sector: u64,
}
impl BlockDevice for VirtioBlkPci {
    fn block_size(&self) -> u64 {
        512
    }
    fn block_count(&self) -> u64 {
        self.sectors
    }
    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), &'static str> {
        validate_range(512, self.sectors, lba, buffer.len())?;
        if buffer.len() != 512 {
            return Err("probe driver supports one block");
        }
        unsafe { self.request(VIRTIO_BLK_T_IN, lba, Some((buffer.as_mut_ptr(), 512))) }
    }
    fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), &'static str> {
        validate_range(512, self.sectors, lba, buffer.len())?;
        if buffer.len() != 512 {
            return Err("probe driver supports one block");
        }
        unsafe {
            self.request(
                VIRTIO_BLK_T_OUT,
                lba,
                Some((buffer.as_ptr() as *mut u8, 512)),
            )
        }
    }
    fn flush(&mut self) -> Result<(), &'static str> {
        unsafe { self.request(VIRTIO_BLK_T_FLUSH, 0, None) }
    }
}

unsafe fn out8(port: u16, value: u8) {
    core::arch::asm!("out dx, al", in("dx") port, in("al") value, options(nostack, nomem));
}
unsafe fn out16(port: u16, value: u16) {
    core::arch::asm!("out dx, ax", in("dx") port, in("ax") value, options(nostack, nomem));
}
unsafe fn out32(port: u16, value: u32) {
    core::arch::asm!("out dx, eax", in("dx") port, in("eax") value, options(nostack, nomem));
}
unsafe fn in8(port: u16) -> u8 {
    let value;
    core::arch::asm!("in al, dx", in("dx") port, out("al") value, options(nostack, nomem));
    value
}
unsafe fn in16(port: u16) -> u16 {
    let value;
    core::arch::asm!("in ax, dx", in("dx") port, out("ax") value, options(nostack, nomem));
    value
}
unsafe fn in32(port: u16) -> u32 {
    let value;
    core::arch::asm!("in eax, dx", in("dx") port, out("eax") value, options(nostack, nomem));
    value
}
