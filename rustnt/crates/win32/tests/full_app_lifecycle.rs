use rustnt_abi::{
    STATUS_ACCESS_DENIED, STATUS_ACCESS_VIOLATION, STATUS_INVALID_IMAGE_FORMAT,
    STATUS_NOT_IMPLEMENTED, STATUS_SUCCESS,
};
use rustnt_cm::{RegValue, RegValueType};
use rustnt_loader::pe_exec::parse_base_relocations;
use rustnt_loader::{
    build_minimal_pe32_plus_for_test, map_pe_image, parse_pe32_plus, resolve_api_set,
    IMAGE_SCN_MEM_EXECUTE, IMAGE_SCN_MEM_READ, IMAGE_SCN_MEM_WRITE,
};
use rustnt_pal::cosm_adapter::{CosmPalAdapter, UnconnectedCosmTransport};
use rustnt_pal::{
    Completion, MockPal, ObjectCheckResult, ObjectOpenMode, Pal, RequestKey, ResourceRef,
    SubjectRef, UserRange,
};
use rustnt_win32::{
    GdiCommand, Win32Context, Win32FileSystem, Win32Gui, STD_OUTPUT_HANDLE, WIN32_SHARE_ALL,
};
use rustnt_xwin_bridge::{MockXwinAdapter, WindowMessageKind, WindowRect};

fn test_subject() -> SubjectRef {
    SubjectRef {
        task: ResourceRef {
            slot: 1,
            generation: 1,
        },
        exec_epoch: 0,
    }
}

#[test]
fn e2e_full_win32_console_app_lifecycle() {
    let mut pal = MockPal::new();
    let mut ctx = Win32Context::bootstrap(&mut pal, 1, 2048).unwrap();

    // Build, parse, and map minimal PE32+ into the process address space
    let pe_bytes = build_minimal_pe32_plus_for_test(
        0x0001_4000_0000,
        0x1000,
        IMAGE_SCN_MEM_READ | IMAGE_SCN_MEM_EXECUTE,
    );
    let image = parse_pe32_plus(&pe_bytes).unwrap();
    let pid = ctx.pid;
    let proc = ctx.exec.ps.get_process_mut(pid).unwrap();
    let (mapped_base, entry_va) = map_pe_image(
        &mut pal,
        &mut proc.address_space,
        &image,
        &pe_bytes,
        0x0001_4000_0000,
        10,
        1,
        false,
    )
    .unwrap();
    assert_eq!(mapped_base, 0x0001_4000_0000);
    assert_eq!(entry_va, 0x0001_4000_1000);

    // Win32 VM allocation + console output + registry CRUD
    let heap = ctx.virtual_alloc(&mut pal, 0x2000_0000, 4096).unwrap();
    assert!(ctx.write_console(STD_OUTPUT_HANDLE, "RustNT E2E OK\n"));
    assert_eq!(ctx.console.stdout, b"RustNT E2E OK\n");
    assert!(ctx.reg_create_key("HKLM\\Software\\RustNT", 50).is_some());
    let val = RegValue {
        value_type: RegValueType::Dword,
        data: vec![1, 0, 0, 0],
    };
    assert!(ctx
        .reg_set_value(
            &mut pal,
            "HKLM\\Software\\RustNT",
            "Version",
            val.clone(),
            0
        )
        .is_some());
    assert_eq!(
        ctx.reg_query_value("HKLM\\Software\\RustNT", "Version"),
        Some(&val)
    );

    // Win32 File I/O + IOCP + rename preserves handle identity (I2)
    let mut fs = Win32FileSystem::new(1, 1, 0);
    let iocp = fs.create_iocp(2);
    let fh = fs
        .create_file(
            &mut pal,
            r"\Device\Data\report.txt",
            777,
            0x777,
            test_subject(),
            ObjectOpenMode::ReadWrite,
            WIN32_SHARE_ALL,
        )
        .unwrap();
    assert!(fs.bind_iocp(fh, iocp, 0xCAFE));
    let req_key = fs.submit_write(&mut pal, fh, 128).unwrap();
    assert_eq!(fs.complete_io(req_key, STATUS_SUCCESS, 128), Some(true));
    let pkt = fs.get_queued_completion(iocp).unwrap();
    assert_eq!(pkt.key, 0xCAFE);
    assert_eq!(pkt.status, STATUS_SUCCESS);
    assert_eq!(pkt.information, 128);
    assert!(fs.get_queued_completion(iocp).is_none());

    assert!(fs.rename_file(r"\Device\Data\report.txt", r"\Device\Data\renamed.txt"));
    assert_eq!(fs.handle_data_id(fh), Some(777));
    assert!(fs.close_file(fh));

    // API-set resolution
    assert_eq!(
        resolve_api_set("api-ms-win-core-file-l1-1-0.dll"),
        "kernelbase.dll"
    );

    // Free VM & clean exit
    assert!(ctx.virtual_free(&mut pal, heap));
    assert!(ctx.exit_process(&mut pal, 0));
}

#[test]
fn e2e_full_win32_gui_app_lifecycle() {
    let mut gui = Win32Gui::new();
    let mut adapter = MockXwinAdapter::default();

    let hwnd = gui
        .create_window(
            &mut adapter,
            WindowRect {
                x: 10,
                y: 20,
                width: 800,
                height: 600,
            },
        )
        .unwrap();
    assert!(gui.set_focus(hwnd));
    assert_eq!(
        gui.get_message(hwnd).unwrap().kind,
        WindowMessageKind::Create
    );
    assert_eq!(
        gui.get_message(hwnd).unwrap().kind,
        WindowMessageKind::FocusGained
    );

    assert!(gui
        .post_message(hwnd, WindowMessageKind::KeyDown(13))
        .is_some());
    assert!(gui
        .post_message(hwnd, WindowMessageKind::PointerMove(40, 80))
        .is_some());
    assert_eq!(
        gui.get_message(hwnd).unwrap().kind,
        WindowMessageKind::KeyDown(13)
    );
    assert_eq!(
        gui.get_message(hwnd).unwrap().kind,
        WindowMessageKind::PointerMove(40, 80)
    );

    assert!(gui.begin_paint(hwnd));
    assert!(gui.gdi_submit(hwnd, GdiCommand::Clear(0xFF00_0000)));
    assert!(gui.gdi_submit(
        hwnd,
        GdiCommand::FillRect {
            x: 0,
            y: 0,
            w: 100,
            h: 50,
            color: 0xFFFF_FFFF,
        }
    ));
    assert!(gui.end_paint(&mut adapter, hwnd));

    assert!(gui.destroy_window(&mut adapter, hwnd));
    assert!(gui.post_message(hwnd, WindowMessageKind::Paint).is_none());
    assert!(!gui.begin_paint(hwnd));
}

#[test]
fn e2e_wx_pe_rejected_and_rolled_back() {
    let mut pal = MockPal::new();
    let mut ctx = Win32Context::bootstrap(&mut pal, 1, 1024).unwrap();
    let bytes = build_minimal_pe32_plus_for_test(
        0x0001_4000_0000,
        0x1000,
        IMAGE_SCN_MEM_READ | IMAGE_SCN_MEM_WRITE | IMAGE_SCN_MEM_EXECUTE,
    );
    let image = parse_pe32_plus(&bytes).unwrap();
    let pid = ctx.pid;
    let proc = ctx.exec.ps.get_process_mut(pid).unwrap();
    let baseline_vads = proc.address_space.vad_count();
    let err = map_pe_image(
        &mut pal,
        &mut proc.address_space,
        &image,
        &bytes,
        0x0001_4000_0000,
        99,
        1,
        false,
    )
    .unwrap_err();
    assert_eq!(err, STATUS_ACCESS_DENIED);
    assert_eq!(proc.address_space.vad_count(), baseline_vads);
}

#[test]
fn e2e_unconnected_cosm_pal_never_fakes_success() {
    let mut adapter = CosmPalAdapter::new(UnconnectedCosmTransport, 1, 1);
    assert_eq!(adapter.domain_create(64), Err(STATUS_NOT_IMPLEMENTED));
    let key = RequestKey {
        boot_epoch: 1,
        domain_epoch: 1,
        seq: 1,
    };
    assert_eq!(adapter.io_query(key), None);
    assert_eq!(
        adapter.object_check(1, test_subject(), ObjectOpenMode::Read),
        ObjectCheckResult::Denied
    );
}

#[test]
fn e2e_pe_malformed_inputs_never_panic() {
    let garbage = vec![0xAAu8; 256];
    let inputs: [&[u8]; 5] = [&[], &[0x4D], &[0u8; 64], &garbage, b"MZshort"];
    for input in inputs {
        assert_eq!(
            parse_pe32_plus(input).unwrap_err(),
            STATUS_INVALID_IMAGE_FORMAT
        );
    }
    let bad_reloc = [0u8, 0x10, 0, 0, 4, 0, 0, 0];
    assert_eq!(
        parse_base_relocations(&bad_reloc, 0, bad_reloc.len() as u32).unwrap_err(),
        STATUS_INVALID_IMAGE_FORMAT
    );
}

#[test]
fn e2e_domain_panic_recovery_rejects_stale_completion() {
    let mut pal = MockPal::new();
    let mut ctx = Win32Context::bootstrap(&mut pal, 1, 1024).unwrap();
    let stale_key = ctx.exec.next_key();
    let _new_domain = ctx.exec.recover_domain_panic(&mut pal, 1024).unwrap();
    assert!(!ctx.exec.supervisor.accept_completion(&Completion {
        key: stale_key,
        status: STATUS_SUCCESS,
        information: 0,
    }));
    let fresh_key = ctx.exec.next_key();
    assert!(ctx.exec.supervisor.accept_completion(&Completion {
        key: fresh_key,
        status: STATUS_SUCCESS,
        information: 0,
    }));
}

#[test]
fn e2e_user_range_overflow_boundaries() {
    let bad_ranges = [
        UserRange {
            addr: u64::MAX,
            len: 1,
        },
        UserRange {
            addr: u64::MAX - 1,
            len: 4,
        },
        UserRange {
            addr: 0x0000_7FFF_FFFF_FFFF,
            len: 2,
        },
        UserRange {
            addr: 0x0000_8000_0000_0000,
            len: 1,
        },
        UserRange { addr: 0, len: 1 },
    ];
    for r in bad_ranges {
        assert_eq!(r.validate(4096), Err(STATUS_ACCESS_VIOLATION));
    }
}

#[test]
fn e2e_deterministic_multi_run_replay() {
    let run = || {
        let mut pal = MockPal::new();
        let mut ctx = Win32Context::bootstrap(&mut pal, 7, 1024).unwrap();
        let heap = ctx.virtual_alloc(&mut pal, 0x3000_0000, 4096).unwrap();
        let ev = ctx.create_sync_event(false, false);
        assert!(ctx.set_event(&mut pal, ev));
        assert!(ctx.write_console(STD_OUTPUT_HANDLE, "det"));
        ctx.reg_create_key("HKLM\\Det", 1).unwrap();
        let val = RegValue {
            value_type: RegValueType::Dword,
            data: vec![9, 8, 7, 6],
        };
        let gen = ctx
            .reg_set_value(&mut pal, "HKLM\\Det", "K", val, 0)
            .unwrap();
        let exited = ctx.exit_process(&mut pal, 0);
        (heap, gen, ctx.console.stdout, exited)
    };
    assert_eq!(run(), run());
}
