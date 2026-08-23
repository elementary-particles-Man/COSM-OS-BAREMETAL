use crate::boot::boot_info::BootInfo;
use spin::Mutex;
use uefi::table::boot::MemoryType;

pub const PAGE_SIZE: u64 = 4096;
const BOUNDARY_FRAME: u64 = 1048576; // 4GiB / 4096

#[derive(Debug, Clone, Copy)]
pub struct MemoryRegion {
    pub start_frame: u64,
    pub end_frame: u64,
}

impl MemoryRegion {
    pub fn size_in_frames(&self) -> u64 {
        if self.end_frame > self.start_frame {
            self.end_frame - self.start_frame
        } else {
            0
        }
    }
}

#[derive(Clone, Copy)]
pub struct FrameAllocatorStats {
    pub conventional_total_frames: u64,
    pub bootstrap_frames_under_4g: u64,
    pub extended_frames_above_4g: u64,
    pub active_usable_frames: u64,
}

pub struct CanonicalFrameAllocator {
    regions: [MemoryRegion; 64],
    region_count: usize,
    current_region: usize,
    next_free_frame: u64,
    stats: FrameAllocatorStats,
    initialized: bool,
    extended_activated: bool,
}

impl CanonicalFrameAllocator {
    pub const fn empty() -> Self {
        Self {
            regions: [MemoryRegion {
                start_frame: 0,
                end_frame: 0,
            }; 64],
            region_count: 0,
            current_region: 0,
            next_free_frame: 0,
            stats: FrameAllocatorStats {
                conventional_total_frames: 0,
                bootstrap_frames_under_4g: 0,
                extended_frames_above_4g: 0,
                active_usable_frames: 0,
            },
            initialized: false,
            extended_activated: false,
        }
    }

    pub fn init(&mut self, boot_info: &BootInfo) -> Result<FrameAllocatorStats, &'static str> {
        if self.initialized {
            return Err("FrameAllocator already initialized");
        }
        if boot_info.memory_map_addr == 0 || boot_info.memory_map_entry_count == 0 {
            return Err("Invalid BootInfo memory map");
        }

        let kernel_start = boot_info.kernel_image_addr;
        let kernel_end = kernel_start
            .checked_add(boot_info.kernel_image_size)
            .ok_or("Kernel image address overflow")?;
        let kernel_start_frame = kernel_start / PAGE_SIZE;
        let kernel_end_frame = kernel_end
            .checked_add(PAGE_SIZE)
            .and_then(|x| x.checked_sub(1))
            .map(|x| x / PAGE_SIZE)
            .ok_or("Kernel end frame overflow")?;

        let descriptors = unsafe {
            core::slice::from_raw_parts(
                boot_info.memory_map_addr as *const uefi::table::boot::MemoryDescriptor,
                boot_info.memory_map_entry_count as usize,
            )
        };

        let mut bootstrap_under_4g = 0;
        let mut extended_above_4g = 0;
        let mut total_conventional: u64 = 0;
        let mut reg_count = 0;

        for desc in descriptors {
            if desc.ty == MemoryType::CONVENTIONAL {
                total_conventional = total_conventional
                    .checked_add(desc.page_count)
                    .ok_or("Conventional frame total overflow")?;

                let phys_start = desc.phys_start;
                let phys_end = phys_start
                    .checked_add(
                        desc.page_count
                            .checked_mul(PAGE_SIZE)
                            .ok_or("Memory map page count overflow")?,
                    )
                    .ok_or("Memory map physical address overflow")?;

                let start_frame = phys_start / PAGE_SIZE;
                let end_frame = phys_end / PAGE_SIZE;

                // Split region if it overlaps with kernel
                let overlaps = start_frame < kernel_end_frame && end_frame > kernel_start_frame;

                if overlaps {
                    if start_frame < kernel_start_frame {
                        self.add_region(
                            start_frame,
                            kernel_start_frame,
                            &mut reg_count,
                            &mut bootstrap_under_4g,
                            &mut extended_above_4g,
                        )?;
                    }
                    if end_frame > kernel_end_frame {
                        self.add_region(
                            kernel_end_frame,
                            end_frame,
                            &mut reg_count,
                            &mut bootstrap_under_4g,
                            &mut extended_above_4g,
                        )?;
                    }
                } else {
                    self.add_region(
                        start_frame,
                        end_frame,
                        &mut reg_count,
                        &mut bootstrap_under_4g,
                        &mut extended_above_4g,
                    )?;
                }
            }
        }

        self.regions[0..reg_count].sort_unstable_by_key(|r| r.start_frame);
        self.region_count = reg_count;
        if self.region_count > 0 {
            self.next_free_frame = self.regions[0].start_frame;
        }

        self.stats = FrameAllocatorStats {
            conventional_total_frames: total_conventional,
            bootstrap_frames_under_4g: bootstrap_under_4g,
            extended_frames_above_4g: extended_above_4g,
            active_usable_frames: bootstrap_under_4g,
        };

        self.initialized = true;

        Ok(self.stats)
    }

    fn add_region(
        &mut self,
        start_frame: u64,
        end_frame: u64,
        reg_count: &mut usize,
        bootstrap_under_4g: &mut u64,
        extended_above_4g: &mut u64,
    ) -> Result<(), &'static str> {
        if start_frame >= end_frame {
            return Ok(());
        }

        if end_frame <= BOUNDARY_FRAME {
            if *reg_count >= self.regions.len() {
                return Err("Frame allocator region table overflow");
            }
            self.regions[*reg_count] = MemoryRegion {
                start_frame,
                end_frame,
            };
            *reg_count += 1;
            let region_size = end_frame.checked_sub(start_frame).ok_or("Underflow in region size")?;
            *bootstrap_under_4g = bootstrap_under_4g.checked_add(region_size).ok_or("Usable frames overflow")?;
        } else if start_frame >= BOUNDARY_FRAME {
            if *reg_count >= self.regions.len() {
                return Err("Frame allocator region table overflow");
            }
            self.regions[*reg_count] = MemoryRegion {
                start_frame,
                end_frame,
            };
            *reg_count += 1;
            let region_size = end_frame.checked_sub(start_frame).ok_or("Underflow in region size")?;
            *extended_above_4g = extended_above_4g.checked_add(region_size).ok_or("Extended frames overflow")?;
        } else {
            // crosses boundary
            if *reg_count >= self.regions.len() {
                return Err("Frame allocator region table overflow");
            }
            self.regions[*reg_count] = MemoryRegion {
                start_frame,
                end_frame: BOUNDARY_FRAME,
            };
            *reg_count += 1;
            let usable_size = BOUNDARY_FRAME.checked_sub(start_frame).ok_or("Underflow in usable size")?;
            *bootstrap_under_4g = bootstrap_under_4g.checked_add(usable_size).ok_or("Usable frames overflow")?;
            
            if *reg_count >= self.regions.len() {
                return Err("Frame allocator region table overflow");
            }
            self.regions[*reg_count] = MemoryRegion {
                start_frame: BOUNDARY_FRAME,
                end_frame,
            };
            *reg_count += 1;
            let extended_size = end_frame.checked_sub(BOUNDARY_FRAME).ok_or("Underflow in extended size")?;
            *extended_above_4g = extended_above_4g.checked_add(extended_size).ok_or("Extended frames overflow")?;
        }
        Ok(())
    }

    pub fn activate_extended_memory(&mut self) -> Result<u64, &'static str> {
        if !self.initialized {
            return Err("Cannot activate extended memory before initialization");
        }
        if self.extended_activated {
            return Err("Extended memory is already activated");
        }
        self.extended_activated = true;
        self.stats.active_usable_frames = self.stats
            .active_usable_frames
            .checked_add(self.stats.extended_frames_above_4g)
            .ok_or("Overflow when activating extended memory")?;
        Ok(self.stats.extended_frames_above_4g)
    }

    pub fn allocate_frame(&mut self) -> Option<u64> {
        if !self.initialized {
            return None;
        }

        while self.current_region < self.region_count {
            let region = &self.regions[self.current_region];
            
            let effective_end_frame = if !self.extended_activated && region.end_frame > BOUNDARY_FRAME {
                BOUNDARY_FRAME
            } else {
                region.end_frame
            };

            if self.next_free_frame < effective_end_frame {
                let frame = self.next_free_frame;
                self.next_free_frame = self.next_free_frame.checked_add(1)?;
                if frame == 0 {
                    continue;
                }
                return frame.checked_mul(PAGE_SIZE);
            } else {
                if !self.extended_activated && region.end_frame > BOUNDARY_FRAME && self.next_free_frame >= BOUNDARY_FRAME {
                    return None;
                }
                self.current_region += 1;
                if self.current_region < self.region_count {
                    self.next_free_frame = self.regions[self.current_region].start_frame;
                }
            }
        }
        None
    }

    pub fn allocate_contiguous(&mut self, num_frames: u64) -> Option<u64> {
        if !self.initialized || num_frames == 0 {
            return None;
        }

        while self.current_region < self.region_count {
            let region = &self.regions[self.current_region];
            
            let effective_end_frame = if !self.extended_activated && region.end_frame > BOUNDARY_FRAME {
                BOUNDARY_FRAME
            } else {
                region.end_frame
            };

            if self.next_free_frame == 0 {
                self.next_free_frame = 1;
            }
            if effective_end_frame >= self.next_free_frame
                && effective_end_frame.checked_sub(self.next_free_frame)? >= num_frames
            {
                let start_frame = self.next_free_frame;
                self.next_free_frame = self.next_free_frame.checked_add(num_frames)?;
                return start_frame.checked_mul(PAGE_SIZE);
            } else {
                if !self.extended_activated && region.end_frame > BOUNDARY_FRAME {
                    // Contiguous allocation failed because of boundary. Wait for activation.
                    return None;
                }
                self.current_region += 1;
                if self.current_region < self.region_count {
                    self.next_free_frame = self.regions[self.current_region].start_frame;
                }
            }
        }
        None
    }
    
    pub fn get_stats(&self) -> FrameAllocatorStats {
        self.stats
    }
}

pub static FRAME_ALLOCATOR: Mutex<CanonicalFrameAllocator> =
    Mutex::new(CanonicalFrameAllocator::empty());
