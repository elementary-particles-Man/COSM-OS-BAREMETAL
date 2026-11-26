#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameAllocatorStats {
    pub conventional_total_frames: u64,
    pub bootstrap_frames_under_4g: u64,
    pub extended_frames_above_4g: u64,
    pub total_active_frames: u64,
    pub allocated_frames: u64,
    pub free_active_frames: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryRegion {
    pub start_frame: u64,
    pub end_frame: u64,
    pub next_free_frame: u64,
}

pub const PAGE_SIZE: u64 = 4096;
pub const BOUNDARY_FRAME: u64 = (4 * 1024 * 1024 * 1024) / PAGE_SIZE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostExitReclaimStats {
    pub reclaimed_frames: u64,
    pub bootstrap_frames_under_4g: u64,
    pub extended_frames_above_4g: u64,
}

pub const MAX_MEMORY_REGIONS: usize = 128;

#[derive(Debug, Clone, Copy)]
pub struct RegionAllocator {
    pub regions: [MemoryRegion; MAX_MEMORY_REGIONS],
    pub region_count: usize,
    pub stats: FrameAllocatorStats,
    pub extended_activated: bool,
    pub post_exit_reclaimed: bool,
    pub active_cursor: usize,
}

impl RegionAllocator {
    pub const fn empty() -> Self {
        RegionAllocator {
            regions: [MemoryRegion {
                start_frame: 0,
                end_frame: 0,
                next_free_frame: 0,
            }; MAX_MEMORY_REGIONS],
            region_count: 0,
            stats: FrameAllocatorStats {
                conventional_total_frames: 0,
                bootstrap_frames_under_4g: 0,
                extended_frames_above_4g: 0,
                total_active_frames: 0,
                allocated_frames: 0,
                free_active_frames: 0,
            },
            extended_activated: false,
            post_exit_reclaimed: false,
            active_cursor: 0,
        }
    }

    pub fn init_from_ranges<I>(
        &mut self,
        conventional_ranges: I,
        kernel_start_frame: u64,
        kernel_end_frame: u64,
    ) -> Result<FrameAllocatorStats, &'static str>
    where
        I: Iterator<Item = (u64, u64)>,
    {
        let mut reg_count = 0;
        let mut bootstrap_under_4g = 0;
        let mut extended_above_4g = 0;
        let mut total_conventional: u64 = 0;

        for (start_frame, end_frame) in conventional_ranges {
            if start_frame >= end_frame {
                continue;
            }

            let frames_in_desc = end_frame
                .checked_sub(start_frame)
                .ok_or("Overflow calculating conventional frames")?;
            total_conventional = total_conventional
                .checked_add(frames_in_desc)
                .ok_or("Overflow calculating total conventional frames")?;

            let overlap = start_frame < kernel_end_frame && end_frame > kernel_start_frame;
            if overlap {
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

        self.regions[0..reg_count].sort_unstable_by_key(|r| r.start_frame);
        self.region_count = reg_count;

        self.stats = FrameAllocatorStats {
            conventional_total_frames: total_conventional,
            bootstrap_frames_under_4g: bootstrap_under_4g,
            extended_frames_above_4g: extended_above_4g,
            total_active_frames: bootstrap_under_4g,
            allocated_frames: 0,
            free_active_frames: bootstrap_under_4g,
        };
        self.recompute_cursor();

        Ok(self.stats)
    }

    fn add_region(
        &mut self,
        mut start_frame: u64,
        end_frame: u64,
        reg_count: &mut usize,
        bootstrap_under_4g: &mut u64,
        extended_above_4g: &mut u64,
    ) -> Result<(), &'static str> {
        if start_frame == 0 {
            start_frame = 1;
        }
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
                next_free_frame: start_frame,
            };
            *reg_count += 1;
            let region_size = end_frame
                .checked_sub(start_frame)
                .ok_or("Underflow in region size")?;
            *bootstrap_under_4g = bootstrap_under_4g
                .checked_add(region_size)
                .ok_or("Usable frames overflow")?;
        } else if start_frame >= BOUNDARY_FRAME {
            if *reg_count >= self.regions.len() {
                return Err("Frame allocator region table overflow");
            }
            self.regions[*reg_count] = MemoryRegion {
                start_frame,
                end_frame,
                next_free_frame: start_frame,
            };
            *reg_count += 1;
            let region_size = end_frame
                .checked_sub(start_frame)
                .ok_or("Underflow in region size")?;
            *extended_above_4g = extended_above_4g
                .checked_add(region_size)
                .ok_or("Extended frames overflow")?;
        } else {
            if *reg_count >= self.regions.len() {
                return Err("Frame allocator region table overflow");
            }
            self.regions[*reg_count] = MemoryRegion {
                start_frame,
                end_frame: BOUNDARY_FRAME,
                next_free_frame: start_frame,
            };
            *reg_count += 1;
            let usable_size = BOUNDARY_FRAME
                .checked_sub(start_frame)
                .ok_or("Underflow in usable size")?;
            *bootstrap_under_4g = bootstrap_under_4g
                .checked_add(usable_size)
                .ok_or("Usable frames overflow")?;

            if *reg_count >= self.regions.len() {
                return Err("Frame allocator region table overflow");
            }
            self.regions[*reg_count] = MemoryRegion {
                start_frame: BOUNDARY_FRAME,
                end_frame,
                next_free_frame: BOUNDARY_FRAME,
            };
            *reg_count += 1;
            let extended_size = end_frame
                .checked_sub(BOUNDARY_FRAME)
                .ok_or("Underflow in extended size")?;
            *extended_above_4g = extended_above_4g
                .checked_add(extended_size)
                .ok_or("Extended frames overflow")?;
        }
        Ok(())
    }

    pub fn activate_extended_memory(&mut self) -> Result<u64, &'static str> {
        if self.extended_activated {
            return Err("Extended memory is already activated");
        }

        let new_total = self
            .stats
            .total_active_frames
            .checked_add(self.stats.extended_frames_above_4g)
            .ok_or("Overflow when adding extended frames to total_active_frames")?;
        let new_free = self
            .stats
            .free_active_frames
            .checked_add(self.stats.extended_frames_above_4g)
            .ok_or("Overflow when adding extended frames to free_active_frames")?;

        self.extended_activated = true;
        self.stats.total_active_frames = new_total;
        self.stats.free_active_frames = new_free;
        self.recompute_cursor();

        Ok(self.stats.extended_frames_above_4g)
    }

    pub fn reclaim_ranges<I>(
        &mut self,
        ranges: I,
        kernel_start_frame: u64,
        kernel_end_frame: u64,
    ) -> Result<PostExitReclaimStats, &'static str>
    where
        I: Iterator<Item = (u64, u64)>,
    {
        if self.region_count == 0 || self.region_count > MAX_MEMORY_REGIONS {
            return Err("Frame allocator is not initialized");
        }
        if self.post_exit_reclaimed {
            return Err("Post-EBS memory has already been reclaimed");
        }
        if kernel_start_frame >= kernel_end_frame {
            return Err("Invalid kernel frame range");
        }

        let mut staged = *self;
        let mut stats = PostExitReclaimStats {
            reclaimed_frames: 0,
            bootstrap_frames_under_4g: 0,
            extended_frames_above_4g: 0,
        };

        for (range_start, range_end) in ranges {
            if range_start >= range_end {
                return Err("Invalid post-EBS reclaim range");
            }

            if range_start < kernel_start_frame {
                let prefix_end = core::cmp::min(range_end, kernel_start_frame);
                staged.add_reclaim_part(range_start, prefix_end, &mut stats)?;
            }
            if range_end > kernel_end_frame {
                let suffix_start = core::cmp::max(range_start, kernel_end_frame);
                staged.add_reclaim_part(suffix_start, range_end, &mut stats)?;
            }
        }

        staged.regions[0..staged.region_count].sort_unstable_by_key(|r| r.start_frame);
        staged.post_exit_reclaimed = true;
        staged.recompute_cursor();
        *self = staged;
        Ok(stats)
    }

    fn add_reclaim_part(
        &mut self,
        mut start_frame: u64,
        end_frame: u64,
        stats: &mut PostExitReclaimStats,
    ) -> Result<(), &'static str> {
        if start_frame == 0 {
            start_frame = 1;
        }
        if start_frame >= end_frame {
            return Ok(());
        }

        if start_frame < BOUNDARY_FRAME && end_frame > BOUNDARY_FRAME {
            self.add_reclaim_part(start_frame, BOUNDARY_FRAME, stats)?;
            return self.add_reclaim_part(BOUNDARY_FRAME, end_frame, stats);
        }

        for region in &self.regions[..self.region_count] {
            if start_frame < region.end_frame && end_frame > region.start_frame {
                return Err("Reclaimed range overlaps an existing allocator region");
            }
        }
        if self.region_count >= MAX_MEMORY_REGIONS {
            return Err("Frame allocator region table overflow");
        }

        let frames = end_frame
            .checked_sub(start_frame)
            .ok_or("Underflow in reclaimed range size")?;
        self.regions[self.region_count] = MemoryRegion {
            start_frame,
            end_frame,
            next_free_frame: start_frame,
        };
        self.region_count += 1;

        stats.reclaimed_frames = stats
            .reclaimed_frames
            .checked_add(frames)
            .ok_or("Reclaimed frames overflow")?;
        if end_frame <= BOUNDARY_FRAME {
            stats.bootstrap_frames_under_4g = stats
                .bootstrap_frames_under_4g
                .checked_add(frames)
                .ok_or("Reclaimed bootstrap frames overflow")?;
            self.stats.bootstrap_frames_under_4g = self
                .stats
                .bootstrap_frames_under_4g
                .checked_add(frames)
                .ok_or("Usable frames overflow")?;
            if !self.extended_activated {
                self.stats.total_active_frames = self
                    .stats
                    .total_active_frames
                    .checked_add(frames)
                    .ok_or("Active frames overflow")?;
                self.stats.free_active_frames = self
                    .stats
                    .free_active_frames
                    .checked_add(frames)
                    .ok_or("Free frames overflow")?;
            }
        } else {
            stats.extended_frames_above_4g = stats
                .extended_frames_above_4g
                .checked_add(frames)
                .ok_or("Reclaimed extended frames overflow")?;
            self.stats.extended_frames_above_4g = self
                .stats
                .extended_frames_above_4g
                .checked_add(frames)
                .ok_or("Extended frames overflow")?;
            if self.extended_activated {
                self.stats.total_active_frames = self
                    .stats
                    .total_active_frames
                    .checked_add(frames)
                    .ok_or("Active frames overflow")?;
                self.stats.free_active_frames = self
                    .stats
                    .free_active_frames
                    .checked_add(frames)
                    .ok_or("Free frames overflow")?;
            }
        }
        Ok(())
    }

    pub fn allocate_frame(&mut self) -> Option<u64> {
        let mut i = self.active_cursor;
        while i < self.region_count {
            let region = &mut self.regions[i];

            if !self.extended_activated && region.start_frame >= BOUNDARY_FRAME {
                break;
            }

            if region.next_free_frame < region.end_frame {
                let frame = region.next_free_frame;

                let new_next_free = frame.checked_add(1)?;
                let phys_addr = frame.checked_mul(PAGE_SIZE)?;
                let new_allocated = self.stats.allocated_frames.checked_add(1)?;
                let new_free = self.stats.free_active_frames.checked_sub(1)?;

                region.next_free_frame = new_next_free;
                self.stats.allocated_frames = new_allocated;
                self.stats.free_active_frames = new_free;
                if new_next_free >= region.end_frame {
                    self.recompute_cursor();
                }

                return Some(phys_addr);
            }

            i += 1;
            self.active_cursor = i;
        }
        None
    }

    pub fn allocate_contiguous(&mut self, num_frames: u64) -> Option<u64> {
        if num_frames == 0 {
            return None;
        }

        for i in 0..self.region_count {
            let region = &mut self.regions[i];

            if !self.extended_activated && region.start_frame >= BOUNDARY_FRAME {
                break;
            }

            if region.next_free_frame < region.end_frame {
                let available = region.end_frame.checked_sub(region.next_free_frame)?;
                if available >= num_frames {
                    let start_frame = region.next_free_frame;

                    let new_next_free = start_frame.checked_add(num_frames)?;
                    let phys_addr = start_frame.checked_mul(PAGE_SIZE)?;
                    let new_allocated = self.stats.allocated_frames.checked_add(num_frames)?;
                    let new_free = self.stats.free_active_frames.checked_sub(num_frames)?;

                    region.next_free_frame = new_next_free;
                    self.stats.allocated_frames = new_allocated;
                    self.stats.free_active_frames = new_free;
                    if self.active_cursor == i && new_next_free >= region.end_frame {
                        self.recompute_cursor();
                    }

                    return Some(phys_addr);
                }
            }
        }
        None
    }

    pub fn recompute_cursor(&mut self) {
        let mut idx = 0;
        while idx < self.region_count {
            let region = &self.regions[idx];
            if !self.extended_activated && region.start_frame >= BOUNDARY_FRAME {
                break;
            }
            if region.next_free_frame < region.end_frame {
                self.active_cursor = idx;
                return;
            }
            idx += 1;
        }
        self.active_cursor = idx;
    }

    pub fn get_stats(&self) -> FrameAllocatorStats {
        self.stats
    }
}

pub fn checked_frame_range(
    phys_start: u64,
    page_count: u64,
) -> Result<Option<(u64, u64)>, &'static str> {
    if page_count == 0 {
        return Ok(None);
    }
    if phys_start % PAGE_SIZE != 0 {
        return Err("Physical start is not page aligned");
    }
    let byte_size = page_count
        .checked_mul(PAGE_SIZE)
        .ok_or("Page count multiplication overflow")?;
    let phys_end = phys_start
        .checked_add(byte_size)
        .ok_or("Physical end overflow")?;

    let start_frame = phys_start / PAGE_SIZE;
    let end_frame = phys_end / PAGE_SIZE;

    Ok(Some((start_frame, end_frame)))
}
