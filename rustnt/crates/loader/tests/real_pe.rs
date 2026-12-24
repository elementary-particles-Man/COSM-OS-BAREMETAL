use rustnt_loader::{map_pe_image, parse_pe32_plus};
use rustnt_mm::AddressSpace;
use rustnt_pal::{MockPal, Pal, ResourceRef};

#[test]
fn real_mingw_pe_parse_map_and_read_entry_bytes() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/hello.exe"
    ))
    .expect("fixture");
    let image = parse_pe32_plus(&bytes).expect("parse real PE");
    assert_eq!(image.image_base, 0x140000000);
    assert_eq!(image.entry_point_rva, 0x1000);
    assert_eq!(image.sections.len(), 3);

    let mut pal = MockPal::new();
    let domain: ResourceRef = pal.domain_create(64).unwrap();
    let mut aspace = AddressSpace::new(domain);
    let (base, entry) = map_pe_image(
        &mut pal,
        &mut aspace,
        &image,
        &bytes,
        0x140000000,
        42,
        1,
        false,
    )
    .expect("map real PE");
    assert_eq!(base, 0x140000000);
    assert_eq!(entry, 0x140001000);
    // Entry bytes must be readable from user memory: mov eax, 42; ret
    let opcode = aspace.read_user_memory(entry, 4).expect("read entry");
    assert_eq!(opcode, vec![0xB8, 42, 0x00, 0x00]);
    // The loaded image location must be reflected into the PEB.
    let peb = rustnt_ps::init_peb_image(&mut aspace, &mut pal, base, entry).expect("init peb");
    assert_eq!(peb.image_base, 0x140000000);
    assert_eq!(peb.entry_point, 0x140001000);
    let data = aspace
        .read_user_memory(rustnt_ps::PEB_ADDR, 32)
        .expect("read peb");
    assert_eq!(
        u64::from_le_bytes(data[0..8].try_into().unwrap()),
        0x140000000
    );
    assert_eq!(
        u64::from_le_bytes(data[8..16].try_into().unwrap()),
        0x140001000
    );
}
