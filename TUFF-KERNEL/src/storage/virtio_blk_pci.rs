use super::block_device::{validate_range, BlockDevice, PhysicalIoError};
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
    pub bus: u16,
    pub slot: u16,
    pub device_id: u32,
    io_base: u16,
    pub sectors: u64,
    queue_ptr: *mut u8,
    queue_size: u16,
    next_avail: u16,
    last_used: u16,
    dma_bounce_ptr: *mut u8,
    quarantined: bool,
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
            dma_bounce_ptr: core::ptr::null_mut(),
            quarantined: false,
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

        // Allocate 4096-byte driver-owned DMA bounce buffer below 4GiB
        let bounce_phys = crate::memory::frame_allocator::FRAME_ALLOCATOR
            .lock()
            .allocate_contiguous(1)
            .ok_or("VirtIO DMA bounce buffer allocation failed")?;
        if bounce_phys >= 0x1_0000_0000 {
            return Err("VirtIO DMA bounce buffer is above 4GiB");
        }
        let dma_bounce_ptr = bounce_phys as *mut u8;
        core::ptr::write_bytes(dma_bounce_ptr, 0, 4096);

        out32(self.io_base + 0x08, (queue_phys >> 12) as u32);
        if in32(self.io_base + 0x08) != (queue_phys >> 12) as u32 {
            return Err("VirtIO QueuePFN readback mismatch");
        }
        serial_println!(
            "TUFF-STORAGE [VIRTIO]: bus={} slot={} queue_size={} queue_phys=0x{:x} bounce_phys=0x{:x} capacity_sectors={}",
            self.bus,
            self.slot,
            queue_size,
            queue_phys,
            bounce_phys,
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
            dma_bounce_ptr,
            quarantined: false,
        })
    }

    unsafe fn reset_and_quarantine(&mut self) {
        self.quarantined = true;
        // Writing 0 to Device Status register causes a hardware device reset
        out8(self.io_base + 0x12, 0);
        fence(Ordering::SeqCst);
        let reset_status = in8(self.io_base + 0x12);
        if reset_status != 0 {
            serial_println!(
                "TUFF-STORAGE [VIRTIO]: DEVICE RESET INCOMPLETE bus={} slot={} status=0x{:x}",
                self.bus,
                self.slot,
                reset_status
            );
        }
        // Acknowledge failure state
        out8(self.io_base + 0x12, STATUS_FAILED);
        fence(Ordering::SeqCst);
        serial_println!(
            "TUFF-STORAGE [VIRTIO]: DEVICE RESET & QUARANTINED bus={} slot={} io_base=0x{:x}",
            self.bus,
            self.slot,
            self.io_base
        );
    }

    unsafe fn request(
        &mut self,
        kind: u32,
        lba: u64,
        buffer: Option<(*mut u8, u32)>,
    ) -> Result<(), &'static str> {
        if self.quarantined {
            return Err("VirtIO device is quarantined due to previous timeout/failure");
        }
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
        let mut expected_dma_len: u32 = 0;
        if let Some((data, len)) = buffer {
            expected_dma_len = len;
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
        let avail_slot = self.next_avail % self.queue_size;
        write_volatile(avail.add(2 + avail_slot as usize), 0);
        if self.next_avail == u16::MAX {
            serial_println!(
                "TUFF-STORAGE: VIRTIO_AVAIL_WRAP_PRE device={} counter=65535",
                self.device_id
            );
        }
        self.next_avail = self.next_avail.wrapping_add(1);
        if self.next_avail == 0 {
            serial_println!(
                "TUFF-STORAGE: VIRTIO_AVAIL_WRAP_POST device={} counter=0",
                self.device_id
            );
        }
        write_volatile(avail.add(1), self.next_avail);
        fence(Ordering::SeqCst);
        out16(self.io_base + 0x10, 0);

        let used_const = used as *const u16;
        let mut timed_out = true;
        for _ in 0..1_000_000 {
            if read_volatile(used_const.add(1)) != self.last_used {
                timed_out = false;
                break;
            }
        }
        if timed_out {
            self.reset_and_quarantine();
            return Err("VirtIO request timeout");
        }
        fence(Ordering::SeqCst);

        // Validate used-index advancement
        let current_used_idx = read_volatile(used_const.add(1));
        if current_used_idx != self.last_used.wrapping_add(1) {
            self.reset_and_quarantine();
            return Err("VirtIO used index advanced by more than one entry");
        }

        // Structure of virtq_used:
        // offset 0: flags (u16)
        // offset 2: idx (u16)
        // offset 4 + 8*slot: ring[slot] (id: u32, len: u32)
        let used_slot = (self.last_used % self.queue_size) as usize;
        let elem_ptr = self.queue_ptr.add(layout.used_offset as usize + 4 + used_slot * 8);
        let used_id = read_volatile(elem_ptr as *const u32);
        let completed_len = read_volatile(elem_ptr.add(4) as *const u32);

        if self.last_used == u16::MAX {
            serial_println!(
                "TUFF-STORAGE: VIRTIO_USED_WRAP_PRE device={} counter=65535",
                self.device_id
            );
        }
        self.last_used = self.last_used.wrapping_add(1);
        if self.last_used == 0 {
            serial_println!(
                "TUFF-STORAGE: VIRTIO_USED_WRAP_POST device={} counter=0",
                self.device_id
            );
        }
        if used_id != 0 {
            self.reset_and_quarantine();
            return Err("VirtIO used descriptor id mismatch");
        }

        // For read requests (VIRTIO_BLK_T_IN), device returns bytes transferred + 1 status byte
        if kind == VIRTIO_BLK_T_IN && expected_dma_len > 0 {
            if completed_len != expected_dma_len.saturating_add(1) {
                self.reset_and_quarantine();
                return Err("VirtIO completion length mismatch for read request");
            }
        }

        match read_volatile(status) {
            VIRTIO_BLK_S_OK => Ok(()),
            1 => {
                if kind == VIRTIO_BLK_T_IN && !self.dma_bounce_ptr.is_null() {
                    core::ptr::write_bytes(self.dma_bounce_ptr, 0, 4096);
                }
                Err("VirtIO device I/O error")
            }
            2 => {
                if kind == VIRTIO_BLK_T_IN && !self.dma_bounce_ptr.is_null() {
                    core::ptr::write_bytes(self.dma_bounce_ptr, 0, 4096);
                }
                Err("VirtIO unsupported request")
            }
            _ => {
                if kind == VIRTIO_BLK_T_IN && !self.dma_bounce_ptr.is_null() {
                    core::ptr::write_bytes(self.dma_bounce_ptr, 0, 4096);
                }
                Err("VirtIO invalid request status")
            }
        }
    }
}

impl VirtioBlkPci {
    fn io_write_blocks(&mut self, lba: u64, buf: &[u8]) -> Result<usize, PhysicalIoError> {
        if self.quarantined {
            return Err(PhysicalIoError::WriteFailed);
        }
        validate_range(512, self.sectors, lba, buf.len())
            .map_err(|_| PhysicalIoError::WriteFailed)?;
        if buf.is_empty() || buf.len() % 512 != 0 {
            return Err(PhysicalIoError::InvalidRequest);
        }
        if self.dma_bounce_ptr.is_null() {
            return Err(PhysicalIoError::WriteFailed);
        }
        let total_len = buf.len();
        let mut offset = 0;
        let mut current_lba = lba;

        while offset < total_len {
            let chunk_len = core::cmp::min(total_len - offset, 4096);
            let len_u32 = u32::try_from(chunk_len).map_err(|_| PhysicalIoError::InvalidRequest)?;
            unsafe {
                core::ptr::copy_nonoverlapping(
                    buf.as_ptr().add(offset),
                    self.dma_bounce_ptr,
                    chunk_len,
                );
                self.request(VIRTIO_BLK_T_OUT, current_lba, Some((self.dma_bounce_ptr, len_u32)))
                    .map_err(|_| PhysicalIoError::WriteFailed)?;
            }
            offset += chunk_len;
            current_lba += (chunk_len / 512) as u64;
        }

        Ok(total_len)
    }

    fn io_flush_device(&mut self) -> Result<(), PhysicalIoError> {
        if self.quarantined {
            return Err(PhysicalIoError::FlushFailed);
        }
        unsafe {
            self.request(VIRTIO_BLK_T_FLUSH, 0, None)
                .map_err(|_| PhysicalIoError::FlushFailed)
        }
    }

    fn io_read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<usize, PhysicalIoError> {
        if self.quarantined {
            return Err(PhysicalIoError::ReadbackFailed);
        }
        validate_range(512, self.sectors, lba, buf.len())
            .map_err(|_| PhysicalIoError::ReadbackFailed)?;
        if buf.is_empty() || buf.len() % 512 != 0 {
            return Err(PhysicalIoError::InvalidRequest);
        }
        if self.dma_bounce_ptr.is_null() {
            return Err(PhysicalIoError::ReadbackFailed);
        }
        let total_len = buf.len();
        let mut offset = 0;
        let mut current_lba = lba;

        while offset < total_len {
            let chunk_len = core::cmp::min(total_len - offset, 4096);
            let len_u32 = u32::try_from(chunk_len).map_err(|_| PhysicalIoError::InvalidRequest)?;
            unsafe {
                self.request(VIRTIO_BLK_T_IN, current_lba, Some((self.dma_bounce_ptr, len_u32)))
                    .map_err(|_| PhysicalIoError::ReadbackFailed)?;
                core::ptr::copy_nonoverlapping(
                    self.dma_bounce_ptr,
                    buf.as_mut_ptr().add(offset),
                    chunk_len,
                );
            }
            offset += chunk_len;
            current_lba += (chunk_len / 512) as u64;
        }

        Ok(total_len)
    }
}

impl BlockDevice for VirtioBlkPci {
    fn block_size(&self) -> u64 { 512 }

    fn block_count(&self) -> u64 { self.sectors }

    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), &'static str> {
        self.io_read_blocks(lba, buffer).map(|_| ()).map_err(|_| "VirtIO read failed")
    }

    fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), &'static str> {
        self.io_write_blocks(lba, buffer).map(|_| ()).map_err(|_| "VirtIO write failed")
    }

    fn flush(&mut self) -> Result<(), &'static str> {
        self.io_flush_device().map_err(|_| "VirtIO flush failed")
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
