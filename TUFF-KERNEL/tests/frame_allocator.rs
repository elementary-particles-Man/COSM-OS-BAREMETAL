#[path = "../src/memory/region_allocator.rs"]
mod region_allocator;

#[cfg(test)]
mod tests {
    use super::region_allocator::{RegionAllocator, PAGE_SIZE};

    #[test]
    fn test_allocator_basics() {
        let mut alloc = RegionAllocator::empty();
        
        let regions = [(10, 12), (20, 25)];
        let stats = alloc.init_from_ranges(regions.into_iter(), 0, 0).unwrap();
        
        assert_eq!(stats.bootstrap_frames_under_4g, 7);
        assert_eq!(stats.extended_frames_above_4g, 0);
        assert_eq!(stats.total_active_frames, 7);
        assert_eq!(stats.free_active_frames, 7);
        assert_eq!(stats.allocated_frames, 0);

        let phys = alloc.allocate_contiguous(3).unwrap();
        assert_eq!(phys, 20 * PAGE_SIZE);

        let phys2 = alloc.allocate_frame().unwrap();
        assert_eq!(phys2, 10 * PAGE_SIZE);

        let phys3 = alloc.allocate_frame().unwrap();
        assert_eq!(phys3, 11 * PAGE_SIZE);

        let phys4 = alloc.allocate_frame().unwrap();
        assert_eq!(phys4, 23 * PAGE_SIZE);
        
        let stats = alloc.get_stats();
        assert_eq!(stats.allocated_frames, 6);
        assert_eq!(stats.free_active_frames, 1);
    }

    #[test]
    fn test_extended_activation() {
        let mut alloc = RegionAllocator::empty();
        
        let regions = [(10, 15), (1048576, 1048580)];
        let stats = alloc.init_from_ranges(regions.into_iter(), 0, 0).unwrap();
        
        assert_eq!(stats.bootstrap_frames_under_4g, 5);
        assert_eq!(stats.extended_frames_above_4g, 4);
        assert_eq!(stats.total_active_frames, 5);
        
        assert!(alloc.allocate_contiguous(6).is_none());
        assert!(alloc.allocate_contiguous(5).is_some());
        assert!(alloc.allocate_frame().is_none());
        
        let added = alloc.activate_extended_memory().unwrap();
        assert_eq!(added, 4);
        
        assert!(alloc.activate_extended_memory().is_err());
        
        let stats2 = alloc.get_stats();
        assert_eq!(stats2.total_active_frames, 9);
        assert_eq!(stats2.free_active_frames, 4);
        
        let phys = alloc.allocate_frame().unwrap();
        assert_eq!(phys, 1048576 * PAGE_SIZE);
    }

    #[test]
    fn test_checked_frame_range() {
        use super::region_allocator::checked_frame_range;

        // Valid cases
        let res = checked_frame_range(0x1000, 2).unwrap();
        assert_eq!(res, Some((1, 3)));

        // Empty range
        let res2 = checked_frame_range(0x2000, 0).unwrap();
        assert_eq!(res2, None);

        // Not aligned
        let err1 = checked_frame_range(0x1001, 1);
        assert_eq!(err1, Err("Physical start is not page aligned"));

        // Multiplication overflow
        let max_pages = u64::MAX / PAGE_SIZE + 1;
        let err2 = checked_frame_range(0x1000, max_pages);
        assert_eq!(err2, Err("Page count multiplication overflow"));

        // Physical end addition overflow
        let err3 = checked_frame_range(u64::MAX - 4095, 2);
        assert_eq!(err3, Err("Physical end overflow"));
    }
}
