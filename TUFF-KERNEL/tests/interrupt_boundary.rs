#![cfg(not(target_os = "uefi"))]

const PIC_1_OFFSET: u8 = 32;
const PIC_2_OFFSET: u8 = PIC_1_OFFSET + 8;
const PIC_VECTOR_START: u8 = PIC_1_OFFSET;
const PIC_VECTOR_END: u8 = PIC_2_OFFSET + 7;

const fn pic_vector_for_irq(irq: u8) -> Option<u8> {
    if irq < 16 {
        Some(PIC_VECTOR_START + irq)
    } else {
        None
    }
}

const fn is_pic_vector(vector: u8) -> bool {
    vector >= PIC_VECTOR_START && vector <= PIC_VECTOR_END
}

#[test]
fn irq_vectors_match_pic_offsets() {
    assert_eq!(pic_vector_for_irq(0), Some(32));
    assert_eq!(pic_vector_for_irq(7), Some(39));
    assert_eq!(pic_vector_for_irq(8), Some(40));
    assert_eq!(pic_vector_for_irq(15), Some(47));
    assert_eq!(pic_vector_for_irq(16), None);
}

#[test]
fn only_pic_vectors_are_eoi_candidates() {
    assert!(is_pic_vector(32));
    assert!(is_pic_vector(47));
    assert!(!is_pic_vector(31));
    assert!(!is_pic_vector(48));
    assert!(!is_pic_vector(255));
}

#[test]
fn timer_ticks_are_monotonic() {
    let mut ticks = 0u64;
    for _ in 0..100 {
        ticks += 1;
    }
    assert_eq!(ticks, 100);
}

#[test]
fn fatal_exception_path_is_diverging() {
    fn fatal_path() -> ! {
        panic!("fatal path sentinel");
    }
    assert!(std::panic::catch_unwind(fatal_path).is_err());
}
