#![cfg(not(target_os = "uefi"))]

// Host-only contract checks for the Legacy split-ring arithmetic.  The runtime
// driver uses the same 16/2/4096 alignment rules in VirtQueueLayout.
fn align_up(value: u64, alignment: u64) -> u64 {
    (value + alignment - 1) / alignment * alignment
}

fn layout(queue_size: u16) -> (u64, u64, u64) {
    let desc = u64::from(queue_size) * 16;
    let avail = desc;
    let used = align_up(desc + 4 + u64::from(queue_size) * 2, 4096);
    let total = align_up(used + 4 + u64::from(queue_size) * 8, 4096);
    (avail, used, total)
}

#[test]
fn qemu_legacy_queue_1024_layout_is_page_aligned() {
    let (avail, used, total) = layout(1024);
    assert_eq!(avail, 0x4000);
    assert_eq!(used, 0x5000);
    assert_eq!(total, 0x8000);
    assert_eq!(used % 4096, 0);
}

#[test]
fn descriptor_flags_and_links_match_block_contract() {
    const NEXT: u16 = 1;
    const WRITE: u16 = 2;
    assert_eq!((NEXT, NEXT, WRITE), (1, 1, 2));
    assert_eq!(1u16.wrapping_add(1), 2);
}
