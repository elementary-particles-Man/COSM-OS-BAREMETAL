#![cfg(not(target_os = "uefi"))]
#[path = "../src/memory/region_allocator.rs"]
mod region_allocator;

#[cfg(test)]
mod tests {
    use super::region_allocator::{RegionAllocator, BOUNDARY_FRAME, PAGE_SIZE};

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

    #[test]
    fn test_reclaim_under_4g_becomes_active() {
        let mut alloc = RegionAllocator::empty();
        alloc
            .init_from_ranges([(10, 15)].into_iter(), 100, 101)
            .unwrap();

        let reclaimed = alloc
            .reclaim_ranges([(20, 23)].into_iter(), 100, 101)
            .unwrap();
        assert_eq!(reclaimed.reclaimed_frames, 3);
        assert_eq!(reclaimed.bootstrap_frames_under_4g, 3);
        assert_eq!(reclaimed.extended_frames_above_4g, 0);
        assert_eq!(alloc.get_stats().total_active_frames, 8);
        assert_eq!(alloc.get_stats().free_active_frames, 8);

        for expected in [10, 11, 12, 13, 14, 20, 21, 22] {
            assert_eq!(alloc.allocate_frame(), Some(expected * PAGE_SIZE));
        }
        assert!(alloc.allocate_frame().is_none());
    }

    #[test]
    fn test_reclaim_above_4g_waits_for_activation() {
        let mut alloc = RegionAllocator::empty();
        alloc
            .init_from_ranges([(10, 15)].into_iter(), 100, 101)
            .unwrap();

        let reclaimed = alloc
            .reclaim_ranges(
                [(BOUNDARY_FRAME + 2, BOUNDARY_FRAME + 7)].into_iter(),
                100,
                101,
            )
            .unwrap();
        assert_eq!(reclaimed.reclaimed_frames, 5);
        assert_eq!(reclaimed.bootstrap_frames_under_4g, 0);
        assert_eq!(reclaimed.extended_frames_above_4g, 5);
        assert_eq!(alloc.get_stats().total_active_frames, 5);

        for _ in 0..5 {
            assert!(alloc.allocate_frame().is_some());
        }
        assert!(alloc.allocate_frame().is_none());

        assert_eq!(alloc.activate_extended_memory(), Ok(5));
        assert_eq!(
            alloc.allocate_frame(),
            Some((BOUNDARY_FRAME + 2) * PAGE_SIZE)
        );
    }

    #[test]
    fn test_reclaim_excludes_kernel_image() {
        let mut alloc = RegionAllocator::empty();
        alloc
            .init_from_ranges([(1, 10)].into_iter(), 15, 20)
            .unwrap();

        let reclaimed = alloc
            .reclaim_ranges([(10, 30)].into_iter(), 15, 20)
            .unwrap();
        assert_eq!(reclaimed.reclaimed_frames, 15);

        while let Some(phys) = alloc.allocate_frame() {
            let frame = phys / PAGE_SIZE;
            assert!(!(15..20).contains(&frame));
        }
    }

    #[test]
    fn test_reclaim_overlap_is_transactional() {
        let mut alloc = RegionAllocator::empty();
        alloc
            .init_from_ranges([(10, 20)].into_iter(), 100, 101)
            .unwrap();
        let before_count = alloc.region_count;
        let before_regions = alloc.regions;
        let before_stats = alloc.stats;

        assert_eq!(
            alloc.reclaim_ranges([(19, 25)].into_iter(), 100, 101),
            Err("Reclaimed range overlaps an existing allocator region")
        );
        assert_eq!(alloc.region_count, before_count);
        assert_eq!(alloc.regions, before_regions);
        assert_eq!(
            alloc.stats.conventional_total_frames,
            before_stats.conventional_total_frames
        );
        assert_eq!(
            alloc.stats.total_active_frames,
            before_stats.total_active_frames
        );
        assert_eq!(
            alloc.stats.free_active_frames,
            before_stats.free_active_frames
        );
    }

    #[test]
    fn test_reclaim_second_call_is_rejected() {
        let mut alloc = RegionAllocator::empty();
        alloc
            .init_from_ranges([(10, 15)].into_iter(), 100, 101)
            .unwrap();
        assert!(alloc
            .reclaim_ranges([(20, 22)].into_iter(), 100, 101)
            .is_ok());
        assert_eq!(
            alloc.reclaim_ranges([(30, 32)].into_iter(), 100, 101),
            Err("Post-EBS memory has already been reclaimed")
        );
    }

    #[test]
    fn test_allocator_cursor_lifecycle_and_contiguous_differential() {
        let mut alloc = RegionAllocator::empty();
        let regions = [(10, 14), (20, 25), (30, 35)];
        alloc.init_from_ranges(regions.into_iter(), 0, 0).unwrap();

        // Initially cursor should be at region 0
        assert_eq!(alloc.active_cursor, 0);

        // Region 0 only has 4 frames (10..14). Requesting 5 frames skips region 0 and allocates from region 1!
        let c_addr = alloc.allocate_contiguous(5).unwrap();
        assert_eq!(c_addr, 20 * PAGE_SIZE);
        // Region 1 is depleted, but region 0 is not yet depleted, so cursor remains 0
        assert_eq!(alloc.active_cursor, 0);

        // Deplete region 0
        for expected in 10..14 {
            assert_eq!(alloc.allocate_frame(), Some(expected * PAGE_SIZE));
        }

        // Region 0 is depleted, region 1 is already depleted, cursor should advance past region 1 directly to region 2
        assert_eq!(alloc.active_cursor, 2);

        // Allocating from region 2
        assert_eq!(alloc.allocate_frame(), Some(30 * PAGE_SIZE));
        assert_eq!(alloc.active_cursor, 2);

        // Now reclaim a new range at (5, 8) which is sorted before region 0 (index 0)
        // Note: reclaim requires not yet reclaimed
        let mut alloc2 = RegionAllocator::empty();
        alloc2.init_from_ranges([(20, 22), (30, 32)].into_iter(), 100, 101).unwrap();
        // Deplete first region (20..22)
        assert_eq!(alloc2.allocate_frame(), Some(20 * PAGE_SIZE));
        assert_eq!(alloc2.allocate_frame(), Some(21 * PAGE_SIZE));
        // Cursor advanced to 1
        assert_eq!(alloc2.active_cursor, 1);

        // Now reclaim range (10, 12). After reclaim and sort, (10, 12) becomes index 0!
        alloc2.reclaim_ranges([(10, 12)].into_iter(), 100, 101).unwrap();
        // active_cursor must be recomputed to 0 because index 0 has free frames!
        assert_eq!(alloc2.active_cursor, 0);
        assert_eq!(alloc2.allocate_frame(), Some(10 * PAGE_SIZE));
        assert_eq!(alloc2.allocate_frame(), Some(11 * PAGE_SIZE));
        // Region 0 depleted, index 1 (20..22) depleted, cursor moves to 2 (30..32)
        assert_eq!(alloc2.active_cursor, 2);
        assert_eq!(alloc2.allocate_frame(), Some(30 * PAGE_SIZE));
    }
}
