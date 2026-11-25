use super::block_device::{validate_range, BlockIoDevice, PhysicalIoError};
use crate::bus::pcie;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

const VENDOR: u16 = 0x1AF4;
const DEVICE: u16 = 0x1001;
const VIRTIO_BLK_T_IN: u32 = 0;
const VIRTIO_BLK_T_OUT: u32 = 1;
const VIRTIO_BLK_T_FLUSH: u32 = 4;
const VIRTIO_BLK_S_OK: u8 = 0;
const STATUS_ACK: u8 = 1;
const STATUS_DRIVER: u8 = 2;
const STATUS_DRIVER_OK: u8 = 4;

#[repr(C)]
#[derive(Clone, Copy)]
struct Descriptor {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

pub struct VirtioBlkPci {
    pub bus: u16,
    pub slot: u16,
    pub device_id: u32,
    io_base: u16,
    pub sectors: u64,
    queue_ptr: *mut u8,
    queue_size: u16,
    next_avail: u16,
    last_used: u16,
}

impl VirtioBlkPci {
    pub unsafe fn probe() -> Result<Self, &'static str> {
        let (bus, slot) = pcie::find_legacy_virtio_block()?;
        Self::probe_at(bus, slot)
    }

    pub unsafe fn probe_at(bus: u16, slot: u16) -> Result<Self, &'static str> {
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
        if pcie::config_read(bus, slot, 4) & 0x5 != 0x5 {
            return Err("VirtIO PCI I/O or bus-master enable failed");
        }
        let device_id = ((bus as u32) << 16) | (slot as u32);
        let mut device = Self {
            bus,
            slot,
            device_id,
            io_base,
            sectors: 0,
            queue_ptr: core::ptr::null_mut(),
            queue_size: 0,
            next_avail: 0,
            last_used: 0,
        };
        Ok(device.initialize()?)
    }

    unsafe fn initialize(&mut self) -> Result<Self, &'static str> {
        out8(self.io_base + 0x12, 0);
        out8(self.io_base + 0x12, STATUS_ACK);
        out8(self.io_base + 0x12, STATUS_ACK | STATUS_DRIVER);
        let device_features = in32(self.io_base);
        let wanted = device_features & (1 << 9);
        if wanted == 0 {
            return Err("VirtIO FLUSH feature is unavailable");
        }
        out32(self.io_base + 4, wanted);
        serial_println!(
            "TUFF-STORAGE [VIRTIO]: bus={} slot={} BAR=0x{:x} HOST-FEATURES=0x{:x} FLUSH_OK=true",
            self.bus,
            self.slot,
            self.io_base,
            device_features
        );
        let capacity =
            (in32(self.io_base + 0x14) as u64) | ((in32(self.io_base + 0x18) as u64) << 32);
        if capacity < 8192 {
            return Err("VirtIO probe disk is too small");
        }
        out16(self.io_base + 0x0E, 0);
        let queue_size = in16(self.io_base + 0x0C);
        if queue_size == 0 {
            return Err("VirtIO queue is unavailable");
        }
        let layout = VirtQueueLayout::for_queue(queue_size)?;
        let queue_phys = crate::memory::frame_allocator::FRAME_ALLOCATOR
            .lock()
            .allocate_contiguous(layout.frames() + 1)
            .ok_or("VirtIO DMA queue allocation failed")?;
        if queue_phys >= 0x1_0000_0000 {
            return Err("VirtIO DMA queue is above 4GiB");
        }
        let queue_ptr = queue_phys as *mut u8;
        core::ptr::write_bytes(queue_ptr, 0, (layout.total_bytes + 4096) as usize);
        out32(self.io_base + 0x08, (queue_phys >> 12) as u32);
        if in32(self.io_base + 0x08) != (queue_phys >> 12) as u32 {
            return Err("VirtIO QueuePFN readback mismatch");
        }
        serial_println!(
            "TUFF-STORAGE [VIRTIO]: bus={} slot={} queue_size={} queue_phys=0x{:x} capacity_sectors={}",
            self.bus,
            self.slot,
            queue_size,
            queue_phys,
            capacity
        );
        out8(
            self.io_base + 0x12,
            STATUS_ACK | STATUS_DRIVER | STATUS_DRIVER_OK,
        );
        self.sectors = capacity;
        Ok(Self {
            bus: self.bus,
            slot: self.slot,
            device_id: self.device_id,
            io_base: self.io_base,
            sectors: self.sectors,
            queue_ptr,
            queue_size,
            next_avail: 0,
            last_used: 0,
        })
    }

    unsafe fn request(
        &mut self,
        kind: u32,
        lba: u64,
        buffer: Option<(*mut u8, u32)>,
    ) -> Result<(), &'static str> {
        let layout = VirtQueueLayout::for_queue(self.queue_size)?;
        let request_area = self.queue_ptr.add(layout.total_bytes as usize);
        let header = request_area as *mut RequestHeader;
        (*header).kind = kind;
        (*header).reserved = 0;
        (*header).sector = lba;
        let desc = self.queue_ptr.add(layout.desc_offset as usize) as *mut Descriptor;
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
                flags: if kind == VIRTIO_BLK_T_IN { 3 } else { 1 },
                next: 2,
            };
            count = 3;
        }
        let status = request_area.add(16);
        *status = 0xFF;
        (*desc.add(count - 1)) = Descriptor {
            addr: status as u64,
            len: 1,
            flags: 2,
            next: 0,
        };
        let avail = self.queue_ptr.add(layout.avail_offset as usize) as *mut u16;
        let used = self.queue_ptr.add(layout.used_offset as usize) as *mut u16;
        let slot = self.next_avail % self.queue_size;
        write_volatile(avail.add(2 + slot as usize), 0);
        self.next_avail = self.next_avail.wrapping_add(1);
        write_volatile(avail.add(1), self.next_avail);
        fence(Ordering::SeqCst);
        out16(self.io_base + 0x10, 0);
        let used = used as *const u16;
        for _ in 0..1_000_000 {
            if read_volatile(used.add(1)) != self.last_used {
                break;
            }
        }
        let used_index = read_volatile(used.add(1));
        if used_index == self.last_used {
            return Err("VirtIO request timeout");
        }
        let used_id = read_volatile(used.add(2) as *const u32);
        self.last_used = self.last_used.wrapping_add(1);
        if used_id != 0 {
            return Err("VirtIO used descriptor id mismatch");
        }
        match read_volatile(status) {
            VIRTIO_BLK_S_OK => Ok(()),
            1 => Err("VirtIO device I/O error"),
            2 => Err("VirtIO unsupported request"),
            _ => Err("VirtIO invalid request status"),
        }
    }
}

impl BlockIoDevice for VirtioBlkPci {
    fn write_blocks(&mut self, lba: u64, buf: &[u8]) -> Result<usize, PhysicalIoError> {
        validate_range(512, self.sectors, lba, buf.len())
            .map_err(|_| PhysicalIoError::WriteFailed)?;
        if buf.is_empty() || buf.len() % 512 != 0 {
            return Err(PhysicalIoError::InvalidRequest);
        }
        let len = u32::try_from(buf.len()).map_err(|_| PhysicalIoError::InvalidRequest)?;
        unsafe {
            self.request(VIRTIO_BLK_T_OUT, lba, Some((buf.as_ptr() as *mut u8, len)))
                .map_err(|_| PhysicalIoError::WriteFailed)?;
        }
        Ok(buf.len())
    }

    fn flush_device(&mut self) -> Result<(), PhysicalIoError> {
        unsafe {
            self.request(VIRTIO_BLK_T_FLUSH, 0, None)
                .map_err(|_| PhysicalIoError::FlushFailed)
        }
    }

    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<usize, PhysicalIoError> {
        validate_range(512, self.sectors, lba, buf.len())
            .map_err(|_| PhysicalIoError::ReadbackFailed)?;
        if buf.is_empty() || buf.len() % 512 != 0 {
            return Err(PhysicalIoError::InvalidRequest);
        }
        let len = u32::try_from(buf.len()).map_err(|_| PhysicalIoError::InvalidRequest)?;
        unsafe {
            self.request(VIRTIO_BLK_T_IN, lba, Some((buf.as_mut_ptr(), len)))
                .map_err(|_| PhysicalIoError::ReadbackFailed)?;
        }
        Ok(buf.len())
    }
}

#[derive(Clone, Copy)]
struct VirtQueueLayout {
    desc_offset: u64,
    avail_offset: u64,
    used_offset: u64,
    total_bytes: u64,
}

impl VirtQueueLayout {
    fn for_queue(queue_size: u16) -> Result<Self, &'static str> {
        let desc_bytes = u64::from(queue_size)
            .checked_mul(16)
            .ok_or("VirtIO descriptor size overflow")?;
        let avail_bytes = 4u64
            .checked_add(
                u64::from(queue_size)
                    .checked_mul(2)
                    .ok_or("VirtIO available ring overflow")?,
            )
            .ok_or("VirtIO available ring overflow")?;
        let used_offset = align_up(
            desc_bytes
                .checked_add(avail_bytes)
                .ok_or("VirtIO ring overflow")?,
            4096,
        )?;
        let used_bytes = 4u64
            .checked_add(
                u64::from(queue_size)
                    .checked_mul(8)
                    .ok_or("VirtIO used ring overflow")?,
            )
            .ok_or("VirtIO used ring overflow")?;
        let total_bytes = align_up(
            used_offset
                .checked_add(used_bytes)
                .ok_or("VirtIO queue overflow")?,
            4096,
        )?;
        Ok(Self {
            desc_offset: 0,
            avail_offset: desc_bytes,
            used_offset,
            total_bytes,
        })
    }

    fn frames(self) -> u64 {
        self.total_bytes / 4096
    }
}

fn align_up(value: u64, alignment: u64) -> Result<u64, &'static str> {
    value
        .checked_add(alignment - 1)
        .map(|value| value / alignment * alignment)
        .ok_or("VirtIO alignment overflow")
}

#[repr(C)]
struct RequestHeader {
    kind: u32,
    reserved: u32,
    sector: u64,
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
