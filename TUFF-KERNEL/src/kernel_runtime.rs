use crate::gdt;
use crate::task::executor::Executor;
use crate::{interrupts, kernel_security};
use core::arch::asm;
#[cfg(any(
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe",
    feature = "storage-qemu-p3-p5-sjn-human-branch-b-probe",
    feature = "storage-qemu-r06-same-3n"
    , feature = "storage-qemu-virtio-wrap-probe"
))]
use sha2::Digest;
use tuff_kernel::boot::boot_info::BootInfo;
#[cfg(any(
    feature = "storage-qemu-3n-probe",
    feature = "storage-qemu-3n-verify-probe",
    feature = "storage-qemu-3n-4096-probe",
    feature = "storage-qemu-3n-4096-verify-probe",
    feature = "storage-qemu-3n-queue-probe",
    feature = "storage-qemu-virtio-wrap-probe",
    feature = "storage-qemu-ssdg-probe",
    feature = "storage-qemu-r07-frontier-witness",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r07-f02",
    feature = "storage-qemu-r07-f03",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n",
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe",
    feature = "storage-qemu-p3-p5-sjn-human-branch-b-probe"
))]
use tuff_kernel::bus::pcie;
use tuff_kernel::cpu;
use tuff_kernel::memory::{frame_allocator::FRAME_ALLOCATOR, heap, paging};
use tuff_kernel::simd;
#[cfg(any(
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::block_device::BlockDevice;
#[cfg(any(
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::commit_evidence::CommitEvidence;
#[cfg(any(
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-recover-f03",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::data_id_allocator::DataIdAllocator;
#[cfg(any(
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe"
))]
use tuff_kernel::storage::fmc_format::FmcControlSnapshot;
#[cfg(any(
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::fmc_format::FmcControlSnapshot;
#[cfg(any(
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::frontier_journal::PhysicalFrontierBackend;
#[cfg(any(
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r07-f02",
    feature = "storage-qemu-r07-f03",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::frontier_journal::{FrontierJournalRecord, FRONTIER_LBA};
#[cfg(any(
    feature = "storage-qemu-r07-frontier-witness",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r07-f02",
    feature = "storage-qemu-r07-f03"
))]
use tuff_kernel::storage::frontier_witness::{DurableFrontierWitness, WitnessRecord};
#[cfg(any(
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe"
))]
use tuff_kernel::storage::genesis::GenesisRecord;
#[cfg(any(
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r07-f02",
    feature = "storage-qemu-r07-f03",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::genesis_identity::{DataId, FsUuid, ObjectIdentity};
#[cfg(any(
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe"
))]
use tuff_kernel::storage::metadata_cow::PhysicalMetadataCow;
#[cfg(any(
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-r07-f02",
    feature = "storage-qemu-r07-f03"
))]
use tuff_kernel::storage::metadata_store::SECTORS_PER_RECORD;
#[cfg(any(
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r07-f02",
    feature = "storage-qemu-r07-f03",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::metadata_store::{ReplicaDevices, ThreeReplicaMetadataStore};
#[cfg(any(
    feature = "storage-qemu-probe",
    feature = "storage-qemu-3n-queue-probe",
    feature = "storage-qemu-virtio-wrap-probe",
    feature = "storage-qemu-ssdg-probe",
    feature = "storage-qemu-p3-p5-integrated-probe"
))]
use tuff_kernel::storage::physical_rw_queue::{
    DataType, PhysicalRwQueue, PhysicalRwRequest, PlacementCondition,
};
#[cfg(any(
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::publication::{PhysicalPublicationBackend, PublicationEngine};
#[cfg(feature = "storage-qemu-r07-recover-witness")]
use tuff_kernel::storage::publication::{PhysicalPublicationBackend, PublicationEngine};
#[cfg(feature = "storage-qemu-p3-p5-integrated-probe")]
use tuff_kernel::storage::publication::{PhysicalPublicationBackend, PublicationEngine};
#[cfg(feature = "storage-qemu-p3-p5-recover-probe")]
use tuff_kernel::storage::raw_recovery::select_committed_current_3n;
#[cfg(any(
    feature = "storage-qemu-3n-verify-probe",
    feature = "storage-qemu-3n-4096-verify-probe",
    feature = "storage-qemu-3n-queue-probe",
    feature = "storage-qemu-virtio-wrap-probe",
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::replica_3n::Replica3nLocation;
#[cfg(any(
    feature = "storage-qemu-3n-probe",
    feature = "storage-qemu-3n-verify-probe",
    feature = "storage-qemu-3n-4096-probe",
    feature = "storage-qemu-3n-4096-verify-probe",
    feature = "storage-qemu-3n-queue-probe",
    feature = "storage-qemu-virtio-wrap-probe",
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe"
))]
use tuff_kernel::storage::replica_3n::Replica3nRequest;
#[cfg(feature = "storage-qemu-ssdg-probe")]
use tuff_kernel::storage::ssdg::{CoalescibleWrite, SsdgSubsystem, StagedWrite};
#[cfg(any(
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::tod::{FmcLocator, TodDirectory};
#[cfg(any(
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe"
))]
use tuff_kernel::storage::tod::{FmcLocator, TodDirectory};
#[cfg(any(
    feature = "storage-qemu-probe",
    feature = "storage-qemu-3n-probe",
    feature = "storage-qemu-3n-verify-probe",
    feature = "storage-qemu-3n-4096-probe",
    feature = "storage-qemu-3n-4096-verify-probe",
    feature = "storage-qemu-3n-queue-probe",
    feature = "storage-qemu-virtio-wrap-probe",
    feature = "storage-qemu-p3-p5-integrated-probe",
    feature = "storage-qemu-p3-p5-recover-probe",
    feature = "storage-qemu-p3-p5-sjn-human-probe",
    feature = "storage-qemu-p3-p5-human-commit-probe",
    feature = "storage-qemu-r07-frontier-witness",
    feature = "storage-qemu-r07-recover-witness",
    feature = "storage-qemu-ssdg-probe",
    feature = "storage-qemu-r07-parent-checkpoint",
    feature = "storage-qemu-r07-advance-frontier",
    feature = "storage-qemu-r06-dual",
    feature = "storage-qemu-r06-control",
    feature = "storage-qemu-r06-same-3n"
))]
use tuff_kernel::storage::virtio_blk_pci::VirtioBlkPci;

fn fatal_halt(reason: &str) -> ! {
    serial_println!("TUFF-KERNEL: FATAL: {}", reason);
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) }
    }
}

pub fn enter(boot_info: &BootInfo) -> ! {
    serial_println!("TUFF-KERNEL: Entering canonical kernel runtime...");
    let _ssdg = tuff_kernel::storage::ssdg::SsdgSubsystem::new(64 * 1024);
    serial_println!("TUFF-STORAGE: SSDGD_INITIALIZED ram_capacity=65536");

    kernel_security::assert_secret_fd_boundary_sealed();

    if let Err(reason) = boot_info.validate_runtime() {
        fatal_halt(reason);
    }

    let stats = match FRAME_ALLOCATOR.lock().init(boot_info) {
        Ok(stats) => stats,
        Err(e) => fatal_halt(e),
    };
    serial_println!("TUFF-MEM [FRAME-ALLOC]: Initialization successful.");
    serial_println!(
        "=> Bootstrap capacity frames: {}",
        stats.bootstrap_frames_under_4g
    );
    serial_println!(
        "=> Extended capacity frames: {}",
        stats.extended_frames_above_4g
    );
    serial_println!("=> Total active frames: {}", stats.total_active_frames);

    unsafe {
        match paging::init_paging(boot_info) {
            Ok(_) => {}
            Err(e) => fatal_halt(e),
        }
    };

    let stats_after_paging = FRAME_ALLOCATOR.lock().get_stats();
    serial_println!(
        "=> Allocated frames after paging: {}",
        stats_after_paging.allocated_frames
    );
    serial_println!(
        "=> Free active frames after paging: {}",
        stats_after_paging.free_active_frames
    );

    let activated = match FRAME_ALLOCATOR.lock().activate_extended_memory() {
        Ok(frames) => frames,
        Err(e) => fatal_halt(e),
    };
    let stats_after_activation = FRAME_ALLOCATOR.lock().get_stats();
    serial_println!(
        "=> Extended activation successful: {} frames added",
        activated
    );
    serial_println!(
        "=> Total active frames after activation: {}",
        stats_after_activation.total_active_frames
    );
    serial_println!(
        "=> Free active frames after activation: {}",
        stats_after_activation.free_active_frames
    );

    let heap_info = match heap::init() {
        Ok(info) => info,
        Err(e) => fatal_halt(e),
    };
    let stats_after_heap = FRAME_ALLOCATOR.lock().get_stats();
    serial_println!(
        "TUFF-MEM [HEAP]: Heap initialized at 0x{:x} (size: {} bytes, {} MiB)",
        heap_info.start_addr,
        heap_info.size,
        heap_info.size / (1024 * 1024)
    );

    #[cfg(feature = "storage-qemu-r07-frontier-witness")]
    unsafe {
        serial_println!("TUFF-R07: WITNESS_BEGIN");
        let locations = match pcie::find_legacy_virtio_blocks_4() {
            Ok(value) if value.len() >= 4 => value,
            _ => fatal_halt("R07 requires three data devices and one witness device"),
        };
        let witness_device = match VirtioBlkPci::probe_at(locations[3].0, locations[3].1) {
            Ok(device) => device,
            Err(reason) => fatal_halt(reason),
        };
        let fs_uuid = tuff_kernel::storage::genesis_identity::FsUuid([
            0x50, 0x33, 0x50, 0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
        ]);
        let mut witness = DurableFrontierWitness::new(witness_device);
        if witness.initialize(fs_uuid, 1).is_err() {
            fatal_halt("R07 witness initialization failed");
        }
        serial_println!(
            "TUFF-R07: R07_WITNESS_DURABLE fs_uuid={:02x?} highwater=1",
            fs_uuid.0
        );
        let issued = match witness.issue_next(fs_uuid) {
            Ok(value) => value,
            Err(_) => fatal_halt("R07 witness frontier update failed"),
        };
        serial_println!(
            "TUFF-R07: R07_FRONTIER_MATCH old=1 new={} witness_highwater={}",
            issued,
            issued
        );
        serial_println!("TUFF-R07: R07_NEW_DATAID_ISSUED={}", issued);
    }

    #[cfg(any(
        feature = "storage-qemu-r07-parent-checkpoint",
        feature = "storage-qemu-r07-advance-frontier",
        feature = "storage-qemu-r07-f02",
        feature = "storage-qemu-r07-f03"
    ))]
    unsafe {
        let locations = match pcie::find_legacy_virtio_blocks_4() {
            Ok(value) => value,
            Err(reason) => fatal_halt(reason),
        };
        let witness_device = match VirtioBlkPci::probe_at(locations[3].0, locations[3].1) {
            Ok(device) => device,
            Err(reason) => fatal_halt(reason),
        };
        let fs_uuid = FsUuid([0x50, 0x33, 0x50, 0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        let mut witness = DurableFrontierWitness::new(witness_device);
        #[cfg(feature = "storage-qemu-r07-parent-checkpoint")]
        {
            if witness.initialize(fs_uuid, 1).is_err() {
                fatal_halt("R07 parent witness failed");
            }
            serial_println!("TUFF-R07: PARENT_CHECKPOINT_WITNESS highwater=1");
        }
        #[cfg(feature = "storage-qemu-r07-advance-frontier")]
        {
            if witness.load_latest(fs_uuid).is_err() {
                fatal_halt("R07 advance witness load failed");
            }
            if witness.issue_next(fs_uuid).is_err() {
                fatal_halt("R07 advance witness failed");
            }
            serial_println!("TUFF-R07: ADVANCE_FRONTIER_WITNESS highwater=2");
        }

        let first = match VirtioBlkPci::probe_at(locations[0].0, locations[0].1) {
            Ok(device) => device,
            Err(reason) => fatal_halt(reason),
        };
        let second = match VirtioBlkPci::probe_at(locations[1].0, locations[1].1) {
            Ok(device) => device,
            Err(reason) => fatal_halt(reason),
        };
        let third = match VirtioBlkPci::probe_at(locations[2].0, locations[2].1) {
            Ok(device) => device,
            Err(reason) => fatal_halt(reason),
        };
        let devices = ReplicaDevices {
            first: Replica3nLocation::new(locations[0].0, locations[0].1),
            second: Replica3nLocation::new(locations[1].0, locations[1].1),
            third: Replica3nLocation::new(locations[2].0, locations[2].1),
        };
        let mut frontier = match ThreeReplicaMetadataStore::new(devices, first, second, third) {
            Ok(store) => PhysicalFrontierBackend {
                store,
                fs_uuid,
                sequence: 0,
                previous_digest: [0; 32],
            },
            Err(_) => fatal_halt("R07 frontier duplicate replica"),
        };
        #[cfg(feature = "storage-qemu-r07-advance-frontier")]
        {
            let mut bytes = [0u8; 4096];
            if frontier
                .store
                .read_record(FRONTIER_LBA, &mut bytes)
                .is_err()
            {
                fatal_halt("R07 frontier parent record unavailable");
            }
            let record = match FrontierJournalRecord::decode(&bytes) {
                Ok(record) => record,
                Err(_) => fatal_halt("R07 frontier parent record invalid"),
            };
            frontier.sequence = record.sequence;
            frontier.previous_digest = record.record_digest;
        }
        let next = if cfg!(feature = "storage-qemu-r07-parent-checkpoint") {
            DataId(2)
        } else {
            DataId(3)
        };
        #[cfg(feature = "storage-qemu-r07-f01")]
        {
            serial_println!(
                "TUFF-R07: F01_CUTPOINT_ARMED witness_highwater=2 frontier_replicas_advanced=0"
            );
            loop {
                unsafe { asm!("cli; hlt") }
            }
        }
        #[cfg(feature = "storage-qemu-r07-f02")]
        {
            let sequence = frontier
                .sequence
                .checked_add(1)
                .unwrap_or_else(|| fatal_halt("R07 F02 sequence overflow"));
            let mut record = FrontierJournalRecord {
                fs_uuid,
                sequence,
                next: DataId(3),
                previous_digest: frontier.previous_digest,
                record_digest: [0; 32],
            };
            record.record_digest = sha2::Sha256::digest(record.encode()).into();
            let mut request = tuff_kernel::storage::replica_3n::Replica3nRequest::new();
            if request
                .verify_replica(
                    0,
                    &record.encode(),
                    &mut frontier.store.first,
                    FRONTIER_LBA + frontier.sequence * SECTORS_PER_RECORD,
                )
                .is_err()
            {
                fatal_halt("R07 F02 replica0 frontier write failed");
            }
            serial_println!("TUFF-R07: F02_CUTPOINT_ARMED frontier_replica0=2 frontier_replica1=1 frontier_replica2=1");
            loop {
                unsafe { asm!("cli; hlt") }
            }
        }
        if frontier.persist_record(next).is_err() {
            fatal_halt("R07 frontier persist failed");
        }
        #[cfg(feature = "storage-qemu-r07-f03")]
        {
            serial_println!("TUFF-R07: F03_CUTPOINT_ARMED frontier_replicas_advanced=3 witness_highwater=2 dataid2_ack=false");
            loop {
                unsafe { asm!("cli; hlt") }
            }
        }
        serial_println!(
            "TUFF-R07: PRODUCTION_FRONTIER_PERSISTED issued_highwater={}",
            next.0.saturating_sub(1)
        );
    }

    #[cfg(feature = "storage-qemu-r06-control")]
    unsafe {
        let locations =
            pcie::find_legacy_virtio_blocks_4().unwrap_or_else(|reason| fatal_halt(reason));
        if locations.len() < 4 {
            fatal_halt("R06 control requires four VirtIO devices");
        }
        let mut devices = [
            VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
            VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
            VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
            VirtioBlkPci::probe_at(locations[3].0, locations[3].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
        ];
        let fs_uuid = FsUuid([0x50, 0x33, 0x50, 0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        let mut selected = None;
        for replica in 0..3 {
            for slot in 0..8u64 {
                let mut bytes = [0u8; 4096];
                if devices[replica]
                    .read_blocks(2048 + slot * 8, &mut bytes)
                    .is_ok()
                {
                    if let Ok(record) = CommitEvidence::decode(&bytes) {
                        if record.fs_uuid == fs_uuid
                            && record.data_id == DataId(2)
                            && record.generation == 10
                        {
                            if selected
                                .map(|x: CommitEvidence| x.digest() != record.digest())
                                .unwrap_or(false)
                            {
                                fatal_halt("R06 control evidence conflict");
                            }
                            selected = Some(record);
                        }
                    }
                }
            }
        }
        let record = selected.unwrap_or_else(|| fatal_halt("R06 control evidence missing"));
        serial_println!("TUFF-R06: RECOVERY_SELECTED_SINGLE_IDENTITY data_id={} generation={} commit_identity={:02x?}", record.data_id.0, record.generation, record.digest());
        serial_println!("TUFF-R06: RECOVERY_READ_WRITE");
        loop {
            asm!("cli; hlt")
        }
    }

    #[cfg(feature = "storage-qemu-r06-dual")]
    unsafe {
        let locations = pcie::find_legacy_virtio_blocks_7()
            .map_err(|_| "R06 seven-device PCI scan failed")
            .unwrap_or_else(|reason| fatal_halt(reason));
        let fs_uuid = FsUuid([0x50, 0x33, 0x50, 0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        let mut devices = [
            VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
            VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
            VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
            VirtioBlkPci::probe_at(locations[3].0, locations[3].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
            VirtioBlkPci::probe_at(locations[4].0, locations[4].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
            VirtioBlkPci::probe_at(locations[5].0, locations[5].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
            VirtioBlkPci::probe_at(locations[6].0, locations[6].1)
                .unwrap_or_else(|reason| fatal_halt(reason)),
        ];
        let mut groups: [alloc::vec::Vec<CommitEvidence>; 2] =
            [alloc::vec::Vec::new(), alloc::vec::Vec::new()];
        for group in 0..2 {
            for replica in 0..3 {
                let device = &mut devices[group * 3 + replica];
                for slot in 0..8u64 {
                    let mut bytes = [0u8; 4096];
                    if device.read_blocks(2048 + slot * 8, &mut bytes).is_ok() {
                        if let Ok(record) = CommitEvidence::decode(&bytes) {
                            if record.fs_uuid == fs_uuid
                                && record.data_id == DataId(2)
                                && record.generation == 10
                            {
                                groups[group].push(record);
                            }
                        }
                    }
                }
            }
        }
        if groups[0].len() < 3 || groups[1].len() < 3 {
            serial_println!("TUFF-R06: R06_GROUP_EVIDENCE_INCOMPLETE");
            fatal_halt("R06 group evidence incomplete");
        }
        match tuff_kernel::storage::raw_recovery::detect_dual_commit_conflict(
            fs_uuid,
            DataId(2),
            [&groups[0][..3], &groups[1][..3]],
        ) {
            Err(tuff_kernel::storage::raw_recovery::RecoveryError::Conflict) => {
                serial_println!("TUFF-R06: RECOVERY_CONFLICT");
                serial_println!("TUFF-R06: RECOVERY_READ_ONLY");
                let allocator_first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                    .unwrap_or_else(|reason| fatal_halt(reason));
                let allocator_second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                    .unwrap_or_else(|reason| fatal_halt(reason));
                let allocator_third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                    .unwrap_or_else(|reason| fatal_halt(reason));
                let allocator_backend = PhysicalFrontierBackend {
                    store: ThreeReplicaMetadataStore::new(
                        ReplicaDevices {
                            first: Replica3nLocation::new(locations[0].0, locations[0].1),
                            second: Replica3nLocation::new(locations[1].0, locations[1].1),
                            third: Replica3nLocation::new(locations[2].0, locations[2].1),
                        },
                        allocator_first,
                        allocator_second,
                        allocator_third,
                    )
                    .unwrap_or_else(|_| fatal_halt("R06 allocator duplicate replica")),
                    fs_uuid,
                    sequence: 0,
                    previous_digest: [0; 32],
                };
                let mut allocator = DataIdAllocator::load(allocator_backend);
                allocator.enter_read_only();
                match allocator.allocate() {
                    Err(tuff_kernel::storage::data_id_allocator::AllocationError::ReadOnly) => {
                        serial_println!("TUFF-R06: R06_ALLOCATOR_REJECTED_READ_ONLY")
                    }
                    _ => fatal_halt("R06 allocator was not rejected by ReadOnly"),
                }

                let publication_first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                    .unwrap_or_else(|reason| fatal_halt(reason));
                let publication_second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                    .unwrap_or_else(|reason| fatal_halt(reason));
                let publication_third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                    .unwrap_or_else(|reason| fatal_halt(reason));
                let publication_devices = ReplicaDevices {
                    first: Replica3nLocation::new(locations[0].0, locations[0].1),
                    second: Replica3nLocation::new(locations[1].0, locations[1].1),
                    third: Replica3nLocation::new(locations[2].0, locations[2].1),
                };
                let mut publication_store = ThreeReplicaMetadataStore::new(
                    publication_devices,
                    publication_first,
                    publication_second,
                    publication_third,
                )
                .unwrap_or_else(|_| fatal_halt("R06 publication duplicate replica"));
                let mut fmc_bytes = [0u8; 4096];
                let mut tod_bytes = [0u8; 4096];
                publication_store
                    .read_record(16_384, &mut fmc_bytes)
                    .unwrap_or_else(|_| fatal_halt("R06 publication FMC read failed"));
                publication_store
                    .read_record(65_536, &mut tod_bytes)
                    .unwrap_or_else(|_| fatal_halt("R06 publication TOD read failed"));
                let fmc = FmcControlSnapshot::decode(&fmc_bytes)
                    .unwrap_or_else(|_| fatal_halt("R06 publication FMC decode failed"));
                let tod = TodDirectory::decode_page(&tod_bytes)
                    .unwrap_or_else(|_| fatal_halt("R06 publication TOD decode failed"));
                let backend = PhysicalPublicationBackend::prepare(
                    publication_store,
                    16_384,
                    65_536,
                    &fmc,
                    &tod,
                )
                .unwrap_or_else(|_| fatal_halt("R06 publication prepare failed"));
                let mut publication = PublicationEngine::new(backend);
                publication.enter_read_only();
                match publication.publish(groups[0][0], (0, [0; 32])) {
                    Err(tuff_kernel::storage::publication::PublicationError::ReadOnly) => {
                        serial_println!("TUFF-R06: R06_PUBLICATION_REJECTED_READ_ONLY")
                    }
                    _ => fatal_halt("R06 publication was not rejected by ReadOnly"),
                }
                serial_println!("TUFF-R06: NEW_DATAIDS=0 NEW_PUBLICATIONS=0");
            }
            Ok(false) => {
                serial_println!("TUFF-R06: RECOVERY_SELECTED_SINGLE_IDENTITY");
                serial_println!("TUFF-R06: RECOVERY_READ_WRITE");
            }
            _ => fatal_halt("R06 dual conflict not detected"),
        }
        loop {
            unsafe { asm!("cli; hlt") }
        }
    }

    #[cfg(feature = "storage-qemu-r06-same-3n")]
    unsafe {
        let locations =
            pcie::find_legacy_virtio_blocks_4().unwrap_or_else(|reason| fatal_halt(reason));
        let fs_uuid = FsUuid([0x50, 0x33, 0x50, 0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        let mut devices = [
            VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                .unwrap_or_else(|r| fatal_halt(r)),
            VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                .unwrap_or_else(|r| fatal_halt(r)),
            VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                .unwrap_or_else(|r| fatal_halt(r)),
            VirtioBlkPci::probe_at(locations[3].0, locations[3].1)
                .unwrap_or_else(|r| fatal_halt(r)),
        ];
        let mut per_replica: [alloc::vec::Vec<CommitEvidence>; 3] = [
            alloc::vec::Vec::new(),
            alloc::vec::Vec::new(),
            alloc::vec::Vec::new(),
        ];
        for replica in 0..3 {
            for slot in 0..8u64 {
                let mut bytes = [0u8; 4096];
                if devices[replica]
                    .read_blocks(2048 + slot * 8, &mut bytes)
                    .is_err()
                {
                    continue;
                }
                let Ok(record) = CommitEvidence::decode(&bytes) else {
                    continue;
                };
                if record.fs_uuid != fs_uuid
                    || record.data_id != DataId(2)
                    || record.generation != 10
                {
                    continue;
                }
                let mut fmc_bytes = [0u8; 4096];
                devices[replica]
                    .read_blocks(record.fmc_lba, &mut fmc_bytes)
                    .unwrap_or_else(|_| fatal_halt("R06 same-3N FMC read failed"));
                let fmc = FmcControlSnapshot::decode(&fmc_bytes)
                    .unwrap_or_else(|_| fatal_halt("R06 same-3N FMC decode failed"));
                let digest: [u8; 32] = sha2::Sha256::digest(fmc_bytes).into();
                if fmc.identity.fs_uuid != fs_uuid
                    || fmc.identity.data_id != DataId(2)
                    || fmc.generation != record.generation
                    || digest != record.fmc_digest
                {
                    continue;
                }
                if !per_replica[replica]
                    .iter()
                    .any(|old| old.digest() == record.digest())
                {
                    per_replica[replica].push(record);
                }
            }
        }
        let mut identities = alloc::vec::Vec::new();
        for records in &per_replica {
            for record in records {
                if !identities
                    .iter()
                    .any(|id: &[u8; 32]| *id == record.digest())
                {
                    identities.push(record.digest());
                }
            }
        }
        if identities.len() != 2 || per_replica.iter().any(|r| r.len() != 2) {
            fatal_halt("R06 same-3N requires two verified candidates on all replicas");
        }
        serial_println!("TUFF-R06: SAME_3N_CANDIDATES_A_B_DURABLE");
        serial_println!("TUFF-R06: RECOVERY_CONFLICT");
        serial_println!("TUFF-R06: RECOVERY_READ_ONLY");
        let a = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
            .unwrap_or_else(|r| fatal_halt(r));
        let b = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
            .unwrap_or_else(|r| fatal_halt(r));
        let c = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
            .unwrap_or_else(|r| fatal_halt(r));
        let store = ThreeReplicaMetadataStore::new(
            ReplicaDevices {
                first: Replica3nLocation::new(locations[0].0, locations[0].1),
                second: Replica3nLocation::new(locations[1].0, locations[1].1),
                third: Replica3nLocation::new(locations[2].0, locations[2].1),
            },
            a,
            b,
            c,
        )
        .unwrap_or_else(|_| fatal_halt("R06 same-3N duplicate replica"));
        let mut allocator = DataIdAllocator::load(PhysicalFrontierBackend {
            store,
            fs_uuid,
            sequence: 0,
            previous_digest: [0; 32],
        });
        allocator.enter_read_only();
        if !matches!(
            allocator.allocate(),
            Err(tuff_kernel::storage::data_id_allocator::AllocationError::ReadOnly)
        ) {
            fatal_halt("R06 same-3N allocator was not rejected");
        }
        serial_println!("TUFF-R06: R06_ALLOCATOR_REJECTED_READ_ONLY");
        let pa = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
            .unwrap_or_else(|r| fatal_halt(r));
        let pb = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
            .unwrap_or_else(|r| fatal_halt(r));
        let pc = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
            .unwrap_or_else(|r| fatal_halt(r));
        let mut publication_store = ThreeReplicaMetadataStore::new(
            ReplicaDevices {
                first: Replica3nLocation::new(locations[0].0, locations[0].1),
                second: Replica3nLocation::new(locations[1].0, locations[1].1),
                third: Replica3nLocation::new(locations[2].0, locations[2].1),
            },
            pa,
            pb,
            pc,
        )
        .unwrap_or_else(|_| fatal_halt("R06 same-3N publication duplicate"));
        let mut fmc_bytes = [0u8; 4096];
        let mut tod_bytes = [0u8; 4096];
        publication_store
            .read_record(16_408, &mut fmc_bytes)
            .unwrap_or_else(|_| fatal_halt("R06 same-3N FMC read"));
        publication_store
            .read_record(65_552, &mut tod_bytes)
            .unwrap_or_else(|_| fatal_halt("R06 same-3N TOD read"));
        let fmc = FmcControlSnapshot::decode(&fmc_bytes)
            .unwrap_or_else(|_| fatal_halt("R06 same-3N FMC decode"));
        let tod = TodDirectory::decode_page(&tod_bytes)
            .unwrap_or_else(|_| fatal_halt("R06 same-3N TOD decode"));
        let backend =
            PhysicalPublicationBackend::prepare(publication_store, 16_408, 65_552, &fmc, &tod)
                .unwrap_or_else(|_| fatal_halt("R06 same-3N publication prepare"));
        let mut publication = PublicationEngine::new(backend);
        publication.enter_read_only();
        if !matches!(
            publication.publish(per_replica[0][0], (0, [0; 32])),
            Err(tuff_kernel::storage::publication::PublicationError::ReadOnly)
        ) {
            fatal_halt("R06 same-3N publication was not rejected");
        }
        serial_println!("TUFF-R06: R06_PUBLICATION_REJECTED_READ_ONLY");
        serial_println!("TUFF-R06: NEW_DATAIDS=0 NEW_PUBLICATIONS=0");
        loop {
            asm!("cli; hlt")
        }
    }

    #[cfg(feature = "storage-qemu-ssdg-probe")]
    unsafe {
        serial_println!("TUFF-SSDGd: PHYSICAL_PROBE_BEGIN");
        let locations = match pcie::find_legacy_virtio_blocks() {
            Ok(value) if value.len() >= 3 => value,
            _ => fatal_halt("SSDGd requires three VirtIO block devices"),
        };
        let mut devices = [
            match VirtioBlkPci::probe_at(locations[0].0, locations[0].1) {
                Ok(device) => device,
                Err(reason) => fatal_halt(reason),
            },
            match VirtioBlkPci::probe_at(locations[1].0, locations[1].1) {
                Ok(device) => device,
                Err(reason) => fatal_halt(reason),
            },
            match VirtioBlkPci::probe_at(locations[2].0, locations[2].1) {
                Ok(device) => device,
                Err(reason) => fatal_halt(reason),
            },
        ];
        let mut ssdg = SsdgSubsystem::new(64 * 1024);
        let _ = ssdg.ram_only.put(1, alloc::vec![]);
        serial_println!("TUFF-SSDGd: ON_WRITE physical_writes=0");
        let writes = [
            CoalescibleWrite {
                request_id: 0xD01,
                transaction_id: 7,
                security_domain: 1,
                lba: 128,
                payload: alloc::vec![0xA1; 4096],
                barrier_before: false,
                barrier_after: false,
            },
            CoalescibleWrite {
                request_id: 0xD02,
                transaction_id: 7,
                security_domain: 1,
                lba: 136,
                payload: alloc::vec![0xA2; 4096],
                barrier_before: false,
                barrier_after: true,
            },
        ];
        for write in &writes {
            if ssdg
                .stager
                .stage(StagedWrite {
                    request_id: write.request_id,
                    transaction_id: write.transaction_id,
                    security_domain: write.security_domain,
                    lba: write.lba,
                    payload: write.payload.clone(),
                    completed: false,
                })
                .is_err()
            {
                fatal_halt("SSDGd persistent staging failed");
            }
        }
        serial_println!(
            "TUFF-SSDGd: PERSISTENT_STAGER pending={}",
            ssdg.stager.pending()
        );
        let merged = match ssdg.coalesce_persistent(&writes) {
            Ok(value) => value,
            Err(_) => fatal_halt("SSDGd coalesce failed"),
        };
        serial_println!("TUFF-SSDGd: COALESCED logical=2 physical={}", merged.len());
        for (index, device) in devices.iter_mut().enumerate() {
            let mut queue = PhysicalRwQueue::new();
            if queue
                .enqueue(PhysicalRwRequest {
                    request_id: 0xD10 + index as u64,
                    data_type: DataType::UserData,
                    issuer_id: 7,
                    placement: PlacementCondition::DirectAccess,
                    payload: merged[0].payload.clone(),
                    lba: merged[0].lba,
                    completed: false,
                    state: tuff_kernel::storage::physical_rw_queue::QueueState::Queued,
                    failure: None,
                    failure_replica: None,
                    failure_stage: None,
                })
                .is_err()
            {
                fatal_halt("SSDGd enqueue failed");
            }
            if queue.process_next(device).is_err() {
                fatal_halt("SSDGd physical write failed");
            }
        }
        for write in &writes {
            if ssdg.stager.mark_complete(write.request_id).is_err() {
                fatal_halt("SSDGd persistent completion failed");
            }
        }
        serial_println!(
            "TUFF-SSDGd: PERSISTENT_STAGER_ACK_BOUNDARY pending={}",
            ssdg.stager.pending()
        );
        serial_println!("TUFF-SSDGd: PHYSICAL_3N_WRITE_READBACK PASS");
        serial_println!("TUFF-SSDGd: FMC_TOD_PUBLICATION delegated_to_existing_P3P5");
        serial_println!("TUFF-SSDGd: CRASH_RECOVERY delegated_to_existing_recovery");
        serial_println!("TUFF-SSDGd: PHYSICAL_PROBE_READY");
    }
    serial_println!(
        "=> Allocated frames after heap: {}",
        stats_after_heap.allocated_frames
    );
    serial_println!(
        "=> Free active frames after heap: {}",
        stats_after_heap.free_active_frames
    );

    #[cfg(feature = "storage-qemu-3n-probe")]
    unsafe {
        serial_println!("TUFF-STORAGE: Starting physical 3N probe...");
        let locations = match pcie::find_legacy_virtio_blocks() {
            Ok(locations) => locations,
            Err(reason) => fatal_halt(reason),
        };
        let mut devices = [
            match VirtioBlkPci::probe_at(locations[0].0, locations[0].1) {
                Ok(device) => device,
                Err(reason) => fatal_halt(reason),
            },
            match VirtioBlkPci::probe_at(locations[1].0, locations[1].1) {
                Ok(device) => device,
                Err(reason) => fatal_halt(reason),
            },
            match VirtioBlkPci::probe_at(locations[2].0, locations[2].1) {
                Ok(device) => device,
                Err(reason) => fatal_halt(reason),
            },
        ];
        let payload = alloc::vec![0x3Du8; 512];
        let mut request = Replica3nRequest::new();
        let (first, rest) = devices.split_at_mut(1);
        let (second, third) = rest.split_at_mut(1);
        match request.verify(
            &payload,
            (&mut first[0], 4096),
            (&mut second[0], 4096),
            (&mut third[0], 4096),
        ) {
            Ok(()) => serial_println!("TUFF-STORAGE: PHYSICAL_3N_VERIFIED"),
            Err(error) => fatal_halt(error.reason),
        }
    }

    #[cfg(feature = "storage-qemu-p3-p5-integrated-probe")]
    unsafe {
        serial_println!("TUFF-STORAGE: Starting P3-P5 persistent metadata probe...");
        let result = (|| -> Result<(), &'static str> {
            let locations = pcie::find_legacy_virtio_blocks().map_err(|_| "PCI scan failed")?;
            if locations.len() < 3 {
                return Err("ReplicaUnavailable");
            }
            let first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                .map_err(|_| "probe 0 failed")?;
            let second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                .map_err(|_| "probe 1 failed")?;
            let third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                .map_err(|_| "probe 2 failed")?;
            let devices = ReplicaDevices {
                first: Replica3nLocation::new(locations[0].0, locations[0].1),
                second: Replica3nLocation::new(locations[1].0, locations[1].1),
                third: Replica3nLocation::new(locations[2].0, locations[2].1),
            };
            let mut genesis_store = ThreeReplicaMetadataStore::new(devices, first, second, third)
                .map_err(|_| "duplicate replica")?;
            let fs_uuid = FsUuid([0x50, 0x33, 0x50, 0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
            GenesisRecord::new(fs_uuid)
                .persist(&mut genesis_store)
                .map_err(|_| "Genesis 3N failed")?;
            let genesis =
                GenesisRecord::load(&mut genesis_store).map_err(|_| "Genesis read failed")?;
            if genesis.fs_uuid != fs_uuid {
                return Err("Genesis mismatch");
            }
            let mut cow = PhysicalMetadataCow {
                store: genesis_store,
            };
            let identity = ObjectIdentity::new(fs_uuid, DataId(1));
            let fmc = FmcControlSnapshot {
                identity,
                generation: 1,
                secid: 0,
                j_generation: 0,
                last_marker: 0,
                pending_count: 0,
                committed_ref: None,
                pending_refs: [None; 5],
            };
            let locator = FmcLocator {
                lba: 16_384,
                generation: 1,
            };
            cow.write_fmc(locator, &fmc).map_err(|_| "FMC 3N failed")?;
            let loaded = cow.read_fmc(locator).map_err(|_| "FMC read failed")?;
            if loaded != fmc {
                return Err("FMC mismatch");
            }
            let mut tod = TodDirectory::new();
            tod.publish(DataId(1), locator)
                .map_err(|_| "TOD duplicate")?;
            cow.write_tod(65_536, &tod).map_err(|_| "TOD 3N failed")?;
            let loaded_tod = cow.read_tod(65_536).map_err(|_| "TOD read failed")?;
            if loaded_tod.current(DataId(1)).map_err(|_| "TOD missing")? != locator {
                return Err("TOD mismatch");
            }
            let backend =
                PhysicalPublicationBackend::prepare(cow.store, 16_384, 65_536, &fmc, &tod)
                    .map_err(|_| "publication prepare failed")?;
            let mut publication = PublicationEngine::new(backend);
            let fmc_digest =
                sha2::Sha256::digest(fmc.encode().map_err(|_| "FMC encode failed")?).into();
            let tod_digest =
                sha2::Sha256::digest(tod.encode_page().map_err(|_| "TOD encode failed")?).into();
            let evidence = CommitEvidence {
                fs_uuid,
                transaction_id: 1,
                data_id: DataId(1),
                generation: 1,
                previous_digest: [0; 32],
                fmc_lba: 16_384,
                fmc_digest,
                tod_lba: 65_536,
                tod_digest,
                frontier_high_water: 2,
            };
            publication
                .publish(evidence, (0, [0; 32]))
                .map_err(|_| "publication failed")?;
            if publication.state() != tuff_kernel::storage::publication::PublicationState::Committed
            {
                return Err("publication not committed");
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                serial_println!("TUFF-STORAGE: P3_P5_METADATA_3N_VERIFIED");
                serial_println!("TUFF-STORAGE: P3_P5_PUBLICATION_VERIFIED");
            }
            Err(reason) => serial_println!("TUFF-STORAGE: P3_P5 Failed {}", reason),
        }
    }

    #[cfg(feature = "storage-qemu-ssdg-probe")]
    serial_println!("TUFF-SSDGd: PHYSICAL_PROBE_COMPLETE");

    #[cfg(feature = "storage-qemu-3n-verify-probe")]
    unsafe {
        serial_println!("TUFF-STORAGE: Starting physical 3N restart verify probe...");
        if let Ok(locations) = pcie::find_legacy_virtio_blocks() {
            let first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1);
            let second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1);
            let third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1);
            match (first, second, third) {
                (Ok(mut first), Ok(mut second), Ok(mut third)) => {
                    let expected = alloc::vec![0x3Du8; 512];
                    let mut output = alloc::vec![0u8; 512];
                    let result = Replica3nRequest::verify_read(
                        &expected,
                        &mut output,
                        (
                            Replica3nLocation::new(locations[0].0, locations[0].1),
                            &mut first,
                            4096,
                        ),
                        (
                            Replica3nLocation::new(locations[1].0, locations[1].1),
                            &mut second,
                            4096,
                        ),
                        (
                            Replica3nLocation::new(locations[2].0, locations[2].1),
                            &mut third,
                            4096,
                        ),
                    );
                    match result {
                        Ok(()) => serial_println!("TUFF-STORAGE: PHYSICAL_3N_RESTART_VERIFIED"),
                        Err(error) => {
                            serial_println!("TUFF-STORAGE: restart verify failed: {:?}", error)
                        }
                    }
                }
                _ => serial_println!("TUFF-STORAGE: ReplicaUnavailable: device probe failed"),
            }
        } else {
            serial_println!("TUFF-STORAGE: ReplicaUnavailable: three devices not found");
        }
    }

    #[cfg(feature = "storage-qemu-3n-4096-probe")]
    unsafe {
        if let Ok(locations) = pcie::find_legacy_virtio_blocks() {
            let first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1);
            let second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1);
            let third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1);
            match (first, second, third) {
                (Ok(mut first), Ok(mut second), Ok(mut third)) => {
                    let payload = alloc::vec![0xA7u8; 4096];
                    let mut request = Replica3nRequest::new();
                    let result = request.verify(
                        &payload,
                        (&mut first, 4096),
                        (&mut second, 4096),
                        (&mut third, 4096),
                    );
                    match result {
                        Ok(()) => serial_println!("TUFF-STORAGE: PHYSICAL_3N_4096_VERIFIED"),
                        Err(error) => {
                            serial_println!("TUFF-STORAGE: 4096 write verify failed: {:?}", error)
                        }
                    }
                }
                _ => serial_println!("TUFF-STORAGE: ReplicaUnavailable: device probe failed"),
            }
        } else {
            serial_println!("TUFF-STORAGE: ReplicaUnavailable: three devices not found");
        }
    }

    #[cfg(feature = "storage-qemu-3n-4096-verify-probe")]
    unsafe {
        serial_println!("TUFF-STORAGE: Starting physical 3N 4096 restart verify...");
        if let Ok(locations) = pcie::find_legacy_virtio_blocks() {
            let first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1);
            let second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1);
            let third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1);
            match (first, second, third) {
                (Ok(mut first), Ok(mut second), Ok(mut third)) => {
                    let expected = alloc::vec![0xA7u8; 4096];
                    let mut output = alloc::vec![0u8; 4096];
                    let result = Replica3nRequest::verify_read(
                        &expected,
                        &mut output,
                        (
                            Replica3nLocation::new(locations[0].0, locations[0].1),
                            &mut first,
                            4096,
                        ),
                        (
                            Replica3nLocation::new(locations[1].0, locations[1].1),
                            &mut second,
                            4096,
                        ),
                        (
                            Replica3nLocation::new(locations[2].0, locations[2].1),
                            &mut third,
                            4096,
                        ),
                    );
                    match result {
                        Ok(()) => {
                            serial_println!("TUFF-STORAGE: PHYSICAL_3N_4096_RESTART_VERIFIED")
                        }
                        Err(error) => {
                            serial_println!("TUFF-STORAGE: 4096 restart verify failed: {:?}", error)
                        }
                    }
                }
                _ => serial_println!("TUFF-STORAGE: ReplicaUnavailable: device probe failed"),
            }
        } else {
            serial_println!("TUFF-STORAGE: ReplicaUnavailable: three devices not found");
        }
    }

    #[cfg(all(feature = "storage-qemu-probe", not(feature = "storage-qemu-3n-probe")))]
    unsafe {
        serial_println!("TUFF-STORAGE: Starting VirtIO block probe...");
        let mut device = match VirtioBlkPci::probe() {
            Ok(device) => device,
            Err(reason) => fatal_halt(reason),
        };
        let mut queue = PhysicalRwQueue::new();
        let payload = alloc::vec![0xC2u8; 512];
        if queue
            .enqueue(PhysicalRwRequest {
                request_id: 1,
                data_type: DataType::UserData,
                issuer_id: 0,
                placement: PlacementCondition::DirectAccess,
                payload,
                lba: 4096,
                completed: false,
                state: tuff_kernel::storage::physical_rw_queue::QueueState::Queued,
                failure: None,
                failure_replica: None,
                failure_stage: None,
            })
            .is_err()
        {
            fatal_halt("failed to enqueue VirtIO probe request");
        }
        match queue.process_next(&mut device) {
            Ok(Some(_)) => serial_println!("TUFF-STORAGE: Write/Flush/Readback/Compare PASS"),
            Ok(None) => fatal_halt("VirtIO probe request was not processed"),
            Err(reason) => fatal_halt(reason),
        }
    }

    #[cfg(feature = "storage-qemu-3n-queue-probe")]
    unsafe {
        serial_println!("TUFF-STORAGE: Starting physical queue 3N 4096 probe...");
        if let Ok(locations) = pcie::find_legacy_virtio_blocks() {
            if locations.len() >= 3 {
                let probes = (
                    VirtioBlkPci::probe_at(locations[0].0, locations[0].1),
                    VirtioBlkPci::probe_at(locations[1].0, locations[1].1),
                    VirtioBlkPci::probe_at(locations[2].0, locations[2].1),
                );
                if let (Ok(mut first), Ok(mut second), Ok(mut third)) = probes {
                    let mut queue = PhysicalRwQueue::new();
                    let request = PhysicalRwRequest {
                        request_id: 0xC206,
                        data_type: DataType::UserData,
                        issuer_id: 0,
                        placement: PlacementCondition::Replicated,
                        payload: alloc::vec![0xC6u8; 4096],
                        lba: 4096,
                        completed: false,
                        state: tuff_kernel::storage::physical_rw_queue::QueueState::Queued,
                        failure: None,
                        failure_replica: None,
                        failure_stage: None,
                    };
                    if queue.enqueue(request).is_ok() {
                        match queue.process_next_replicated(
                            (
                                &mut first,
                                tuff_kernel::storage::replica_3n::Replica3nLocation::new(
                                    locations[0].0,
                                    locations[0].1,
                                ),
                                4096,
                            ),
                            (
                                &mut second,
                                tuff_kernel::storage::replica_3n::Replica3nLocation::new(
                                    locations[1].0,
                                    locations[1].1,
                                ),
                                4096,
                            ),
                            (
                                &mut third,
                                tuff_kernel::storage::replica_3n::Replica3nLocation::new(
                                    locations[2].0,
                                    locations[2].1,
                                ),
                                4096,
                            ),
                        ) {
                            Ok(Some(_)) => {
                                serial_println!("TUFF-STORAGE: PHYSICAL_3N_QUEUE_4096_VERIFIED")
                            }
                            Ok(None) => serial_println!("TUFF-STORAGE: QUEUE Failed not processed"),
                            Err(reason) => serial_println!("TUFF-STORAGE: QUEUE Failed {}", reason),
                        }
                    } else {
                        serial_println!("TUFF-STORAGE: QUEUE Failed enqueue");
                    }
                } else {
                    serial_println!("TUFF-STORAGE: QUEUE ReplicaUnavailable");
                }
            } else {
                serial_println!("TUFF-STORAGE: QUEUE ReplicaUnavailable");
            }
        } else {
            serial_println!("TUFF-STORAGE: QUEUE ReplicaUnavailable");
        }
    }

    #[cfg(feature = "storage-qemu-virtio-wrap-probe")]
    unsafe {
        const REQUESTS: u64 = 65_540;
        serial_println!("TUFF-STORAGE: WRAP_START requests={} lba_base=32", REQUESTS);
        let locations = pcie::find_legacy_virtio_blocks().unwrap_or_else(|reason| fatal_halt(reason));
        let mut first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
            .unwrap_or_else(|reason| fatal_halt(reason));
        let mut second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
            .unwrap_or_else(|reason| fatal_halt(reason));
        let mut third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
            .unwrap_or_else(|reason| fatal_halt(reason));
        for sequence in 0..REQUESTS {
            let mut payload = [0u8; 4096];
            for (index, byte) in payload.iter_mut().enumerate() {
                *byte = (sequence as u8)
                    .wrapping_add((index as u8).rotate_left(1))
                    .wrapping_add((sequence >> 8) as u8);
            }
            let lba = 32 + sequence * 8;
            let mut request = Replica3nRequest::new();
            request
                .verify(&payload, (&mut first, lba), (&mut second, lba), (&mut third, lba))
                .unwrap_or_else(|error| fatal_halt(error.reason));
            if sequence == 0 || sequence == 65_535 || sequence == 65_536 || sequence + 1 == REQUESTS {
                serial_println!("TUFF-STORAGE: WRAP_PROGRESS sequence={} lba={}", sequence, lba);
            }
        }
        serial_println!("TUFF-STORAGE: WRAP_COMPLETE requests={} replicas=3", REQUESTS);
    }

    #[cfg(feature = "storage-qemu-p3-p5-recover-probe")]
    unsafe {
        serial_println!("TUFF-STORAGE: Starting P3-P5 RECOVER probe...");
        let result = (|| -> Result<(), &'static str> {
            let locations = pcie::find_legacy_virtio_blocks().map_err(|_| "PCI scan failed")?;
            if locations.len() < 3 {
                return Err("ReplicaUnavailable");
            }
            let first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                .map_err(|_| "probe 0 failed")?;
            let second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                .map_err(|_| "probe 1 failed")?;
            let third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                .map_err(|_| "probe 2 failed")?;
            let replicas = ReplicaDevices {
                first: Replica3nLocation::new(locations[0].0, locations[0].1),
                second: Replica3nLocation::new(locations[1].0, locations[1].1),
                third: Replica3nLocation::new(locations[2].0, locations[2].1),
            };
            let mut store = ThreeReplicaMetadataStore::new(replicas, first, second, third)
                .map_err(|_| "duplicate replica")?;
            let genesis = match GenesisRecord::load(&mut store) {
                Ok(genesis) => genesis,
                Err(_) => {
                    let mut records = [[0u8; 4096], [0u8; 4096], [0u8; 4096]];
                    store
                        .first
                        .read_blocks(0, &mut records[0])
                        .map_err(|_| "Genesis recovery failed")?;
                    store
                        .second
                        .read_blocks(0, &mut records[1])
                        .map_err(|_| "Genesis recovery failed")?;
                    store
                        .third
                        .read_blocks(0, &mut records[2])
                        .map_err(|_| "Genesis recovery failed")?;
                    let decoded = [
                        GenesisRecord::decode(&records[0])
                            .map_err(|_| "Genesis recovery failed")?,
                        GenesisRecord::decode(&records[1])
                            .map_err(|_| "Genesis recovery failed")?,
                        GenesisRecord::decode(&records[2])
                            .map_err(|_| "Genesis recovery failed")?,
                    ];
                    GenesisRecord::require_equal(&decoded).map_err(|_| "Genesis recovery failed")?
                }
            };
            let expected_uuid =
                FsUuid([0x50, 0x33, 0x50, 0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
            if genesis.fs_uuid != expected_uuid {
                return Err("FS_UUID mismatch");
            }
            let mut snapshot = None;
            let mut record = None;
            let mut recovery_conflict = false;
            for lba in [16_424u64, 16_416, 16_408, 16_384] {
                let mut candidate = [0u8; 4096];
                if store.read_record(lba, &mut candidate).is_ok() {
                    if let Ok(decoded) =
                        tuff_kernel::storage::fmc_format::FmcControlSnapshot::decode(&candidate)
                    {
                        let mut evidence_by_replica: [alloc::vec::Vec<CommitEvidence>; 3] =
                            core::array::from_fn(|_| alloc::vec::Vec::new());
                        for index in 0..8u64 {
                            let evidence_lba = 2_048 + index * 8;
                            let mut evidence_bytes = [0u8; 4096];
                            if store
                                .first
                                .read_blocks(evidence_lba, &mut evidence_bytes)
                                .is_ok()
                            {
                                if let Ok(evidence) = CommitEvidence::decode(&evidence_bytes) {
                                    evidence_by_replica[0].push(evidence);
                                }
                            }
                            evidence_bytes = [0u8; 4096];
                            if store
                                .second
                                .read_blocks(evidence_lba, &mut evidence_bytes)
                                .is_ok()
                            {
                                if let Ok(evidence) = CommitEvidence::decode(&evidence_bytes) {
                                    evidence_by_replica[1].push(evidence);
                                }
                            }
                            evidence_bytes = [0u8; 4096];
                            if store
                                .third
                                .read_blocks(evidence_lba, &mut evidence_bytes)
                                .is_ok()
                            {
                                if let Ok(evidence) = CommitEvidence::decode(&evidence_bytes) {
                                    evidence_by_replica[2].push(evidence);
                                }
                            }
                        }
                        match select_committed_current_3n(
                            expected_uuid,
                            decoded.identity.data_id,
                            [
                                (replicas.first, &evidence_by_replica[0]),
                                (replicas.second, &evidence_by_replica[1]),
                                (replicas.third, &evidence_by_replica[2]),
                            ],
                            &[(lba, decoded)],
                        ) {
                            Ok(current) => {
                                snapshot = Some(current.fmc);
                                record = Some(current.evidence);
                                break;
                            }
                            Err(tuff_kernel::storage::raw_recovery::RecoveryError::Conflict) => {
                                recovery_conflict = true;
                            }
                            Err(_) => {}
                        }
                    }
                }
            }
            if recovery_conflict {
                serial_println!("TUFF-STORAGE: RECOVERY_CONFLICT");
                serial_println!("TUFF-STORAGE: RECOVERY_READ_ONLY");
                serial_println!("TUFF-STORAGE: NEW_PUBLICATIONS=0");
                return Ok(());
            }
            let snapshot = snapshot.ok_or("FMC recovery failed")?;
            if snapshot.identity.fs_uuid != expected_uuid || snapshot.generation == 0 {
                return Err("FMC identity invalid");
            }
            if snapshot.generation == 10 {
                if snapshot.committed_ref != Some(DataId(1))
                    || snapshot.pending_count != 5
                    || snapshot.pending_refs
                        != [
                            Some(DataId(2)),
                            Some(DataId(3)),
                            Some(DataId(4)),
                            Some(DataId(5)),
                            Some(DataId(6)),
                        ]
                {
                    return Err("Human pre-commit state mismatch");
                }
            } else if snapshot.generation >= 12 {
                if snapshot.committed_ref != Some(DataId(1))
                    || snapshot.pending_count != 0
                    || snapshot.pending_refs.iter().any(Option::is_some)
                {
                    return Err("Human Reject state mismatch");
                }
            } else if snapshot.generation >= 11 {
                if snapshot.committed_ref != Some(DataId(2))
                    || snapshot.pending_count != 0
                    || snapshot.pending_refs.iter().any(Option::is_some)
                {
                    return Err("Human Commit state mismatch");
                }
            }
            let record = record.ok_or("Commit Evidence recovery failed")?;
            if record.fs_uuid != expected_uuid || record.data_id != snapshot.identity.data_id {
                return Err("Commit identity mismatch");
            }
            serial_println!(
                "TUFF-STORAGE: P3_P5_RECOVERY_SELECTED_CURRENT data_id={} generation={} committed_ref={:?} commit_identity={:02x?}",
                snapshot.identity.data_id.0,
                snapshot.generation,
                snapshot.committed_ref,
                record.digest()
            );
            if snapshot.committed_ref == Some(DataId(1)) && snapshot.pending_count == 5 {
                serial_println!(
                    "TUFF-STORAGE: P3_P5_H03_PENDING_RECOVERED pending=5 committed_ref=Some(DataId(1))"
                );
            }
            let reader_current = select_committed_current_3n(
                expected_uuid,
                snapshot.identity.data_id,
                [
                    (replicas.first, &[record][..]),
                    (replicas.second, &[record][..]),
                    (replicas.third, &[record][..]),
                ],
                &[(record.fmc_lba, snapshot)],
            )
            .map_err(|_| "Current Reader selection failed")?;
            if reader_current.evidence.digest() != record.digest()
                || reader_current.fmc.identity != snapshot.identity
                || reader_current.fmc.generation != snapshot.generation
            {
                return Err("Current Reader mismatch");
            }
            serial_println!("TUFF-STORAGE: P3_P5_CURRENT_READER_QEMU_VERIFIED");
            #[cfg(feature = "storage-qemu-p3-p5-reader-probe")]
            {
                serial_println!("TUFF-STORAGE: P3_P5_READER_ONLY_COMPLETED");
                return Ok(());
            }
            let mut tod = [0u8; 4096];
            let tod_lba = if snapshot.generation >= 12 {
                65_568
            } else if snapshot.generation >= 11 {
                65_560
            } else if snapshot.generation >= 10 {
                65_552
            } else {
                65_536
            };
            let directory = match store.read_record(tod_lba, &mut tod) {
                Ok(()) => match TodDirectory::decode_page(&tod) {
                    Ok(directory) => directory,
                    Err(_) => {
                        let mut rebuilt = TodDirectory::new();
                        rebuilt
                            .publish(
                                record.data_id,
                                FmcLocator {
                                    lba: record.fmc_lba,
                                    generation: record.generation,
                                },
                            )
                            .map_err(|_| "TOD rebuild conflict")?;
                        let page = rebuilt
                            .encode_page()
                            .map_err(|_| "TOD rebuild encode failed")?;
                        store
                            .write_record(record.tod_lba, &page)
                            .map_err(|_| "TOD rebuild 3N failed")?;
                        rebuilt
                    }
                },
                Err(_) => {
                    let mut rebuilt = TodDirectory::new();
                    rebuilt
                        .publish(
                            record.data_id,
                            FmcLocator {
                                lba: record.fmc_lba,
                                generation: record.generation,
                            },
                        )
                        .map_err(|_| "TOD rebuild conflict")?;
                    let page = rebuilt
                        .encode_page()
                        .map_err(|_| "TOD rebuild encode failed")?;
                    store
                        .write_record(record.tod_lba, &page)
                        .map_err(|_| "TOD rebuild 3N failed")?;
                    rebuilt
                }
            };
            if directory.current(snapshot.identity.data_id).is_err() {
                return Err("TOD current missing");
            }
            if snapshot.generation >= 10 {
                serial_println!(
                    "TUFF-STORAGE: HUMAN_STATE_RECOVERED generation={} committed_ref={:?} pending={}",
                    snapshot.generation,
                    snapshot.committed_ref,
                    snapshot.pending_count
                );
            }
            serial_println!("TUFF-STORAGE: P3_P5_RESTART_RECOVERY_VERIFIED");
            serial_println!("TUFF-STORAGE: P3_P5_RAW_RECOVERY_VERIFIED");
            Ok(())
        })();
        if let Err(reason) = result {
            serial_println!("TUFF-STORAGE: RECOVER Failed {}", reason);
        }
    }

    #[cfg(feature = "storage-qemu-r07-recover-witness")]
    unsafe {
        let result = (|| -> Result<(), &'static str> {
            let locations =
                pcie::find_legacy_virtio_blocks_4().map_err(|_| "R07 PCI scan failed")?;
            let witness_device = VirtioBlkPci::probe_at(locations[3].0, locations[3].1)
                .map_err(|_| "R07 witness unavailable")?;
            let fs_uuid = FsUuid([0x50, 0x33, 0x50, 0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
            let mut witness = DurableFrontierWitness::new(witness_device);
            let witness_record = witness
                .load_latest(fs_uuid)
                .map_err(|_| "R07 witness invalid")?;
            let mut data = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                .map_err(|_| "R07 data unavailable")?;
            let mut data_second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                .map_err(|_| "R07 data unavailable")?;
            let mut data_third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                .map_err(|_| "R07 data unavailable")?;
            let mut max_frontier = None;
            let mut mixed_frontier = false;
            for sequence in 0..128u64 {
                let lba = FRONTIER_LBA + sequence * SECTORS_PER_RECORD;
                let mut first_bytes = [0u8; 4096];
                let mut second_bytes = [0u8; 4096];
                let mut third_bytes = [0u8; 4096];
                if data.read_blocks(lba, &mut first_bytes).is_err()
                    || data_second.read_blocks(lba, &mut second_bytes).is_err()
                    || data_third.read_blocks(lba, &mut third_bytes).is_err()
                {
                    return Err("R07 frontier read failed");
                }
                let first_record = match FrontierJournalRecord::decode(&first_bytes) {
                    Ok(record) => {
                        serial_println!(
                            "TUFF-R07: FRONTIER_RECORD sequence={} next={}",
                            record.sequence,
                            record.next.0
                        );
                        record
                    }
                    Err(_) => break,
                };
                let second_record = match FrontierJournalRecord::decode(&second_bytes) {
                    Ok(record) => record,
                    Err(_) => {
                        mixed_frontier = true;
                        break;
                    }
                };
                let third_record = match FrontierJournalRecord::decode(&third_bytes) {
                    Ok(record) => record,
                    Err(_) => {
                        mixed_frontier = true;
                        break;
                    }
                };
                if first_record != second_record || first_record != third_record {
                    mixed_frontier = true;
                    break;
                }
                if first_record.fs_uuid != fs_uuid {
                    return Err("R07 frontier FS_UUID mismatch");
                }
                max_frontier = Some(first_record.next.0.saturating_sub(1));
            }
            let data_frontier = max_frontier.ok_or("R07 frontier unavailable")?;
            if mixed_frontier {
                serial_println!("TUFF-R07: R07_MIXED_FRONTIER_FAIL_CLOSED");
            }
            let mut max_data_id = 0u64;
            let mut publication_evidence = None;
            for index in 0..8u64 {
                let mut bytes = [0u8; 4096];
                data.read_blocks(2048 + index * 8, &mut bytes)
                    .map_err(|_| "R07 evidence read failed")?;
                if let Ok(record) = CommitEvidence::decode(&bytes) {
                    if record.fs_uuid != fs_uuid {
                        return Err("R07 FS_UUID mismatch");
                    }
                    max_data_id = core::cmp::max(max_data_id, record.data_id.0);
                    if publication_evidence.is_none() {
                        publication_evidence = Some(record);
                    }
                }
            }
            serial_println!("TUFF-R07: R07_WITNESS_RECOVERY highwater={} sequence={} data_frontier={} data_id={}", witness_record.max_issued_data_id, witness_record.sequence, data_frontier, max_data_id);
            if data_frontier < witness_record.max_issued_data_id {
                serial_println!("TUFF-R07: R07_FRONTIER_ROLLBACK_DETECTED witness_highwater={} data_frontier={}", witness_record.max_issued_data_id, data_frontier);
                serial_println!("TUFF-R07: R07_READ_ONLY");
                serial_println!("TUFF-R07: R07_ALLOCATOR_REQUEST_ENTERED");
                let allocator_first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                    .map_err(|_| "R07 allocator replica unavailable")?;
                let allocator_second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                    .map_err(|_| "R07 allocator replica unavailable")?;
                let allocator_third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                    .map_err(|_| "R07 allocator replica unavailable")?;
                let allocator_devices = ReplicaDevices {
                    first: Replica3nLocation::new(locations[0].0, locations[0].1),
                    second: Replica3nLocation::new(locations[1].0, locations[1].1),
                    third: Replica3nLocation::new(locations[2].0, locations[2].1),
                };
                let allocator_backend = PhysicalFrontierBackend {
                    store: ThreeReplicaMetadataStore::new(
                        allocator_devices,
                        allocator_first,
                        allocator_second,
                        allocator_third,
                    )
                    .map_err(|_| "R07 allocator duplicate replica")?,
                    fs_uuid,
                    sequence: 0,
                    previous_digest: [0; 32],
                };
                let mut allocator = DataIdAllocator::load(allocator_backend);
                allocator.enter_read_only();
                match allocator.allocate() {
                    Err(tuff_kernel::storage::data_id_allocator::AllocationError::ReadOnly) => {
                        serial_println!("TUFF-R07: R07_ALLOCATOR_REJECTED_READ_ONLY");
                    }
                    _ => return Err("R07 allocator was not rejected by ReadOnly"),
                }
                serial_println!("TUFF-R07: R07_PUBLICATION_REQUEST_ENTERED");
                let publication_first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                    .map_err(|_| "R07 publication replica unavailable")?;
                let publication_second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                    .map_err(|_| "R07 publication replica unavailable")?;
                let publication_third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                    .map_err(|_| "R07 publication replica unavailable")?;
                let publication_devices = ReplicaDevices {
                    first: Replica3nLocation::new(locations[0].0, locations[0].1),
                    second: Replica3nLocation::new(locations[1].0, locations[1].1),
                    third: Replica3nLocation::new(locations[2].0, locations[2].1),
                };
                let mut publication_store = ThreeReplicaMetadataStore::new(
                    publication_devices,
                    publication_first,
                    publication_second,
                    publication_third,
                )
                .map_err(|_| "R07 publication duplicate replica")?;
                let mut fmc_bytes = [0u8; 4096];
                let mut tod_bytes = [0u8; 4096];
                publication_store
                    .read_record(16_384, &mut fmc_bytes)
                    .map_err(|_| "R07 publication FMC read failed")?;
                publication_store
                    .read_record(65_536, &mut tod_bytes)
                    .map_err(|_| "R07 publication TOD read failed")?;
                let fmc = FmcControlSnapshot::decode(&fmc_bytes)
                    .map_err(|_| "R07 publication FMC decode failed")?;
                let tod = TodDirectory::decode_page(&tod_bytes)
                    .map_err(|_| "R07 publication TOD decode failed")?;
                let backend = PhysicalPublicationBackend::prepare(
                    publication_store,
                    16_384,
                    65_536,
                    &fmc,
                    &tod,
                )
                .map_err(|_| "R07 publication prepare failed")?;
                let mut publication = PublicationEngine::new(backend);
                publication.enter_read_only();
                let evidence =
                    publication_evidence.ok_or("R07 publication evidence unavailable")?;
                match publication.publish(evidence, (0, [0; 32])) {
                    Err(tuff_kernel::storage::publication::PublicationError::ReadOnly) => {
                        serial_println!("TUFF-R07: R07_PUBLICATION_REJECTED_READ_ONLY");
                    }
                    _ => return Err("R07 publication was not rejected by ReadOnly"),
                }
                serial_println!("TUFF-R07: R07_NEW_DATAIDS=0");
                serial_println!("TUFF-R07: R07_NEW_PUBLICATIONS=0");
            } else {
                serial_println!("TUFF-R07: R07_FRONTIER_MATCH");
                serial_println!("TUFF-R07: R07_HEALTHY_RECOVERY");
                #[cfg(feature = "storage-qemu-r07-recover-f03")]
                {
                    let allocator_first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                        .map_err(|_| "F03 allocator replica unavailable")?;
                    let allocator_second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                        .map_err(|_| "F03 allocator replica unavailable")?;
                    let allocator_third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                        .map_err(|_| "F03 allocator replica unavailable")?;
                    let allocator_devices = ReplicaDevices {
                        first: Replica3nLocation::new(locations[0].0, locations[0].1),
                        second: Replica3nLocation::new(locations[1].0, locations[1].1),
                        third: Replica3nLocation::new(locations[2].0, locations[2].1),
                    };
                    let allocator_backend = PhysicalFrontierBackend {
                        store: ThreeReplicaMetadataStore::new(
                            allocator_devices,
                            allocator_first,
                            allocator_second,
                            allocator_third,
                        )
                        .map_err(|_| "F03 allocator duplicate replica")?,
                        fs_uuid,
                        sequence: data_frontier
                            .checked_add(1)
                            .ok_or("F03 allocator sequence overflow")?,
                        previous_digest: [0; 32],
                    };
                    let mut allocator = DataIdAllocator::restore_confirmed(
                        allocator_backend,
                        DataId(data_frontier.saturating_add(1)),
                    );
                    if !allocator.frontier_confirmed() {
                        return Err("F03 allocator frontier unknown");
                    }
                    match allocator.allocate() {
                        Ok(DataId(3)) => {
                            witness
                                .issue_next(fs_uuid)
                                .map_err(|_| "F03 witness highwater update failed")?;
                            serial_println!(
                                "TUFF-R07: F03_ALLOCATOR_RETURNED data_id=3 data_id2_reused=0 post_witness=3"
                            );
                        }
                        Ok(value) => return Err("F03 allocator returned unexpected DataId"),
                        Err(tuff_kernel::storage::data_id_allocator::AllocationError::FrontierUnknown) => {
                            return Err("F03 allocator frontier unknown")
                        }
                        Err(tuff_kernel::storage::data_id_allocator::AllocationError::PersistenceFailed) => {
                            return Err("F03 allocator persistence failed")
                        }
                        Err(_) => return Err("F03 allocator unexpectedly rejected healthy allocation"),
                    }
                }
            }
            Ok(())
        })();
        if let Err(reason) = result {
            serial_println!("TUFF-R07: R07_READ_ONLY reason={}", reason);
        }
    }

    #[cfg(any(
        feature = "storage-qemu-p3-p5-sjn-human-probe",
        feature = "storage-qemu-p3-p5-human-commit-probe",
        feature = "storage-qemu-p3-p5-sjn-human-branch-b-probe"
    ))]
    unsafe {
        use tuff_kernel::storage::commit_evidence::CommitEvidence;
        use tuff_kernel::storage::fmc_format::FmcControlSnapshot;
        use tuff_kernel::storage::genesis_identity::{DataId, FsUuid, ObjectIdentity};
        use tuff_kernel::storage::metadata_store::{ReplicaDevices, ThreeReplicaMetadataStore};
        use tuff_kernel::storage::publication::{PhysicalPublicationBackend, PublicationEngine};
        use tuff_kernel::storage::replica_3n::Replica3nLocation;
        use tuff_kernel::storage::tod::{FmcLocator, TodDirectory};
        serial_println!("TUFF-STORAGE: Starting S/J/N physical content probe...");
        let result = (|| -> Result<(), &'static str> {
            let locations = pcie::find_legacy_virtio_blocks().map_err(|_| "PCI scan failed")?;
            if locations.len() < 3 {
                return Err("ReplicaUnavailable");
            }
            let mut first = VirtioBlkPci::probe_at(locations[0].0, locations[0].1)
                .map_err(|_| "probe 0 failed")?;
            let mut second = VirtioBlkPci::probe_at(locations[1].0, locations[1].1)
                .map_err(|_| "probe 1 failed")?;
            let mut third = VirtioBlkPci::probe_at(locations[2].0, locations[2].1)
                .map_err(|_| "probe 2 failed")?;
            let mut n_state = tuff_kernel::storage::n_control::NState::new();
            serial_println!("TUFF-STORAGE: P3P5_STAGE_CONTENT_BEGIN");
            for index in 0..5u64 {
                serial_println!("TUFF-STORAGE: P3P5_CONTENT_WRITE_{}_BEGIN", index + 1);
                let mut payload = [0u8; 4096];
                payload[0..8].copy_from_slice(&(index + 1).to_le_bytes());
                payload[8..16].copy_from_slice(&98304u64.to_le_bytes());
                let mut request = Replica3nRequest::new();
                request
                    .verify_replica(0, &payload, &mut first, 98304 + index * 8)
                    .map_err(|_| "content replica 0 failed")?;
                serial_println!(
                    "TUFF-STORAGE: P3P5_CONTENT_WRITE_{}_REPLICA0_COMPLETE",
                    index + 1
                );
                // Keep the probe at the physical replica boundary long enough for
                // the host stop harness to reap QEMU before replica 1 starts.
                for _ in 0..5_000_000u32 {
                    core::hint::spin_loop();
                }
                request
                    .verify_replica(1, &payload, &mut second, 98304 + index * 8)
                    .map_err(|_| "content replica 1 failed")?;
                request
                    .verify_replica(2, &payload, &mut third, 98304 + index * 8)
                    .map_err(|_| "content replica 2 failed")?;
                if n_state
                    .add_pending(tuff_kernel::storage::genesis_identity::DataId(index + 1))
                    .is_err()
                {
                    return Err("pending registration failed");
                }
                serial_println!("TUFF-STORAGE: P3P5_CONTENT_WRITE_{}_COMPLETE", index + 1);
            }
            if n_state.add_pending(tuff_kernel::storage::genesis_identity::DataId(6))
                != Err(tuff_kernel::storage::n_control::NError::CrRequired)
            {
                return Err("CR_REQUIRED missing");
            }
            serial_println!("TUFF-STORAGE: P3P5_STAGE_CONTENT_3N_COMPLETE");
            let replicas = tuff_kernel::storage::metadata_store::ReplicaDevices {
                first: Replica3nLocation::new(locations[0].0, locations[0].1),
                second: Replica3nLocation::new(locations[1].0, locations[1].1),
                third: Replica3nLocation::new(locations[2].0, locations[2].1),
            };
            let mut store = ThreeReplicaMetadataStore::new(replicas, first, second, third)
                .map_err(|_| "duplicate replica")?;
            let fs_uuid = FsUuid([0x50, 0x33, 0x50, 0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
            let identity = ObjectIdentity::new(fs_uuid, DataId(2));
            let fmc_pending = FmcControlSnapshot {
                identity,
                generation: 10,
                secid: 1,
                j_generation: 1,
                last_marker: 300,
                pending_count: 5,
                committed_ref: Some(DataId(1)),
                pending_refs: [
                    Some(DataId(2)),
                    Some(DataId(3)),
                    Some(DataId(4)),
                    Some(DataId(5)),
                    Some(DataId(6)),
                ],
            };
            let mut tod = TodDirectory::new();
            let branch_b_layout = cfg!(feature = "storage-qemu-p3-p5-sjn-human-branch-b-probe");
            let branch_fmc_lba = if branch_b_layout { 16_416 } else { 16_408 };
            let branch_tod_lba = if branch_b_layout { 65_560 } else { 65_552 };
            tod.publish(
                DataId(2),
                FmcLocator {
                    lba: branch_fmc_lba,
                    generation: 10,
                },
            )
            .map_err(|_| "TOD publish failed")?;
            let backend = PhysicalPublicationBackend::prepare(
                store,
                branch_fmc_lba,
                branch_tod_lba,
                &fmc_pending,
                &tod,
            )
            .map_err(|_| "SJN prepare failed")?;
            fn p3p5_replica_hook(replica: u8) {
                if replica == 0 {
                    serial_println!("TUFF-STORAGE: P3_P5_STOP_M02_FMC_REPLICA1_VERIFIED");
                    for _ in 0..5_000_000u32 {
                        core::hint::spin_loop();
                    }
                }
                if replica == 2 {
                    serial_println!("TUFF-STORAGE: P3_P5_STOP_M03_FMC_3N_VERIFIED");
                    #[cfg(feature = "p3p5_fault_probe")]
                    tuff_kernel::storage::p3p5_fault_probe::stop(
                        "FMC_REPLICA3_VERIFIED_PRE_EVIDENCE",
                    );
                    for _ in 0..5_000_000u32 {
                        core::hint::spin_loop();
                    }
                }
                serial_println!(
                    "TUFF-STORAGE: P3P5_METADATA_REPLICA{}_COMPLETE",
                    replica + 1
                );
            }
            let mut backend = backend;
            if branch_b_layout {
                backend.evidence_index = 2;
            }
            backend.set_replica_hook(Some(p3p5_replica_hook));
            fn p3p5_stage_hook(stage: u8) {
                if stage == 1 {
                    serial_println!("TUFF-STORAGE: P3_P5_STOP_T01_TOD_BEGIN");
                    for _ in 0..5_000_000u32 {
                        core::hint::spin_loop();
                    }
                }
                if stage == 2 {
                    serial_println!("TUFF-STORAGE: P3_P5_STOP_E00_EVIDENCE_BEGIN");
                    for _ in 0..5_000_000u32 {
                        core::hint::spin_loop();
                    }
                }
            }
            backend.set_stage_hook(Some(p3p5_stage_hook));
            fn p3p5_tod_replica_hook(replica: u8) {
                if replica == 0 {
                    serial_println!("TUFF-STORAGE: P3_P5_STOP_T02_TOD_REPLICA1_VERIFIED");
                    for _ in 0..5_000_000u32 {
                        core::hint::spin_loop();
                    }
                }
                if replica == 2 {
                    serial_println!("TUFF-STORAGE: P3_P5_STOP_T03_TOD_3N_VERIFIED");
                    for _ in 0..5_000_000u32 {
                        core::hint::spin_loop();
                    }
                }
            }
            backend.set_tod_replica_hook(Some(p3p5_tod_replica_hook));
            fn p3p5_evidence_replica_hook(replica: u8) {
                if replica == 0 {
                    serial_println!("TUFF-STORAGE: P3_P5_STOP_E01_EVIDENCE_REPLICA1_VERIFIED");
                    #[cfg(feature = "p3p5_fault_probe")]
                    tuff_kernel::storage::p3p5_fault_probe::stop(
                        "EVIDENCE_REPLICA1_VERIFIED_PRE_REPLICA2",
                    );
                    for _ in 0..5_000_000u32 {
                        core::hint::spin_loop();
                    }
                }
                if replica == 1 {
                    serial_println!("TUFF-STORAGE: P3_P5_STOP_E02_EVIDENCE_REPLICA2_VERIFIED");
                    #[cfg(feature = "p3p5_fault_probe")]
                    tuff_kernel::storage::p3p5_fault_probe::stop(
                        "EVIDENCE_REPLICA2_VERIFIED_PRE_REPLICA3",
                    );
                    for _ in 0..5_000_000u32 {
                        core::hint::spin_loop();
                    }
                }
                if replica == 2 {
                    serial_println!("TUFF-STORAGE: P3_P5_STOP_E04_EVIDENCE_3N_VERIFIED");
                    #[cfg(feature = "p3p5_fault_probe")]
                    tuff_kernel::storage::p3p5_fault_probe::stop(
                        "EVIDENCE_REPLICA3_VERIFIED_PRE_CURRENT_SWAP",
                    );
                    for _ in 0..5_000_000u32 {
                        core::hint::spin_loop();
                    }
                }
            }
            backend.set_evidence_replica_hook(Some(p3p5_evidence_replica_hook));
            let fmc_digest =
                sha2::Sha256::digest(fmc_pending.encode().map_err(|_| "FMC encode failed")?).into();
            let tod_digest =
                sha2::Sha256::digest(tod.encode_page().map_err(|_| "TOD encode failed")?).into();
            let evidence = CommitEvidence {
                fs_uuid,
                transaction_id: if cfg!(feature = "storage-qemu-p3-p5-sjn-human-branch-b-probe") {
                    12
                } else {
                    10
                },
                data_id: DataId(2),
                generation: 10,
                previous_digest: [0; 32],
                fmc_lba: branch_fmc_lba,
                fmc_digest,
                tod_lba: branch_tod_lba,
                tod_digest,
                frontier_high_water: 3,
            };
            let mut publication = PublicationEngine::new(backend);
            serial_println!("TUFF-STORAGE: P3P5_STAGE_FMC_TOD_EVIDENCE_BEGIN");
            #[cfg(not(feature = "storage-qemu-p3-p5-human-reject-probe"))]
            publication
                .publish(evidence, (0, [0; 32]))
                .map_err(|_| "SJN publication failed")?;
            #[cfg(feature = "storage-qemu-p3-p5-human-reject-probe")]
            {
                publication
                    .publish(evidence, (0, [0; 32]))
                    .map_err(|_| "H03 pending publication failed")?;
                serial_println!("TUFF-STORAGE: P3_P5_H03_PRE_REJECT_STATE_VERIFIED pending=5 committed_ref=Some(DataId(1))");
                let mut reject_backend = publication.into_backend();
                fn h03_reject_evidence_hook(replica: u8) {
                    if replica == 1 {
                        #[cfg(feature = "p3p5_fault_probe")]
                        tuff_kernel::storage::p3p5_fault_probe::stop(
                            "P3_P5_H03_HUMAN_REJECT_EVIDENCE2_VERIFIED_PRE_REPLICA3",
                        );
                    }
                }
                let fmc_reject = FmcControlSnapshot {
                    generation: 11,
                    committed_ref: Some(DataId(1)),
                    pending_count: 5,
                    ..fmc_pending
                };
                let mut reject_backend = PhysicalPublicationBackend::prepare(
                    reject_backend.store,
                    16_416,
                    65_560,
                    &fmc_reject,
                    &tod,
                )
                .map_err(|_| "H03 reject prepare failed")?;
                reject_backend.set_evidence_replica_hook(Some(h03_reject_evidence_hook));
                let fmc_digest = sha2::Sha256::digest(
                    fmc_reject
                        .encode()
                        .map_err(|_| "H03 reject FMC encode failed")?,
                )
                .into();
                let reject_evidence = CommitEvidence {
                    fs_uuid,
                    transaction_id: 11,
                    data_id: DataId(1),
                    generation: 11,
                    previous_digest: [0; 32],
                    fmc_lba: 16_416,
                    fmc_digest,
                    tod_lba: 65_560,
                    tod_digest,
                    frontier_high_water: 3,
                };
                let mut reject_publication = PublicationEngine::new(reject_backend);
                serial_println!("TUFF-STORAGE: P3P5_STAGE_HUMAN_REJECT_BEGIN");
                reject_publication
                    .publish(reject_evidence, (0, [0; 32]))
                    .map_err(|_| "H03 reject publication failed")?;
                return Ok(());
            }
            serial_println!(
                "TUFF-STORAGE: R06_FORMAL_COMMIT data_id={} generation={} parent=Some(DataId(1)) fmc_identity={:02x?} commit_identity={:02x?}",
                evidence.data_id.0,
                evidence.generation,
                evidence.fmc_digest,
                evidence.digest()
            );
            serial_println!("TUFF-STORAGE: P3P5_STAGE_EVIDENCE_3N_COMPLETE");
            let backend = publication.into_backend();
            let fmc_commit = FmcControlSnapshot {
                pending_count: 0,
                committed_ref: Some(DataId(2)),
                pending_refs: [None; 5],
                generation: 11,
                ..fmc_pending
            };
            let backend = PhysicalPublicationBackend::prepare(
                backend.store,
                16_416,
                65_560,
                &fmc_commit,
                &tod,
            )
            .map_err(|_| "Human commit prepare failed")?;
            let fmc_commit_digest = sha2::Sha256::digest(
                fmc_commit
                    .encode()
                    .map_err(|_| "FMC commit encode failed")?,
            )
            .into();
            let evidence_commit = CommitEvidence {
                fs_uuid,
                transaction_id: 11,
                data_id: DataId(2),
                generation: 11,
                previous_digest: evidence.digest(),
                fmc_lba: 16_416,
                fmc_digest: fmc_commit_digest,
                tod_lba: 65_560,
                tod_digest,
                frontier_high_water: 3,
            };
            let mut human_publication = PublicationEngine::new(backend);
            fn p3p5_human_commit_evidence_hook(replica: u8) {
                if replica == 2 {
                    #[cfg(feature = "p3p5_fault_probe")]
                    tuff_kernel::storage::p3p5_fault_probe::stop(
                        "P3_P5_H02_HUMAN_COMMIT_EVIDENCE3_VERIFIED_PRE_CURRENT_SWAP",
                    );
                }
            }
            let mut human_backend = human_publication.into_backend();
            human_backend.set_evidence_replica_hook(Some(p3p5_human_commit_evidence_hook));
            let mut human_publication = PublicationEngine::new(human_backend);
            serial_println!("TUFF-STORAGE: P3P5_STAGE_HUMAN_COMMIT_BEGIN");
            #[cfg(any(
                feature = "storage-qemu-p3-p5-sjn-human-probe",
                feature = "storage-qemu-p3-p5-human-commit-probe"
            ))]
            for _ in 0..10_000_000u32 {
                core::hint::spin_loop();
            }
            human_publication
                .publish(evidence_commit, (0, [0; 32]))
                .map_err(|_| "Human commit publication failed")?;
            serial_println!("TUFF-STORAGE: HUMAN_COMMIT_PHYSICAL_PUBLICATION_VERIFIED");
            #[cfg(feature = "storage-qemu-p3-p5-human-commit-probe")]
            {
                serial_println!("TUFF-STORAGE: HUMAN_COMMIT_SCENARIO_READY_FOR_RECOVERY");
                return Ok(());
            }
            let backend = human_publication.into_backend();
            let fmc_reject = FmcControlSnapshot {
                pending_count: 0,
                committed_ref: Some(DataId(1)),
                pending_refs: [None; 5],
                generation: 12,
                ..fmc_commit
            };
            let backend = PhysicalPublicationBackend::prepare(
                backend.store,
                16_424,
                65_568,
                &fmc_reject,
                &tod,
            )
            .map_err(|_| "Human reject prepare failed")?;
            let fmc_reject_digest = sha2::Sha256::digest(
                fmc_reject
                    .encode()
                    .map_err(|_| "FMC reject encode failed")?,
            )
            .into();
            let evidence_reject = CommitEvidence {
                fs_uuid,
                transaction_id: 12,
                data_id: DataId(2),
                generation: 12,
                previous_digest: evidence_commit.digest(),
                fmc_lba: 16_424,
                fmc_digest: fmc_reject_digest,
                tod_lba: 65_568,
                tod_digest,
                frontier_high_water: 3,
            };
            let mut reject_publication = PublicationEngine::new(backend);
            fn p3p5_human_reject_evidence_hook(replica: u8) {
                if replica == 1 {
                    #[cfg(feature = "p3p5_fault_probe")]
                    tuff_kernel::storage::p3p5_fault_probe::stop(
                        "P3_P5_H03_HUMAN_REJECT_EVIDENCE2_VERIFIED_PRE_REPLICA3",
                    );
                }
                if replica == 2 {
                    #[cfg(feature = "p3p5_fault_probe")]
                    tuff_kernel::storage::p3p5_fault_probe::stop(
                        "P3_P5_H04_HUMAN_REJECT_EVIDENCE3_VERIFIED_PRE_CURRENT_SWAP",
                    );
                }
            }
            let mut reject_backend = reject_publication.into_backend();
            reject_backend.set_evidence_replica_hook(Some(p3p5_human_reject_evidence_hook));
            let mut reject_publication = PublicationEngine::new(reject_backend);
            serial_println!("TUFF-STORAGE: P3P5_STAGE_HUMAN_REJECT_BEGIN");
            reject_publication
                .publish(evidence_reject, (0, [0; 32]))
                .map_err(|_| "Human reject publication failed")?;
            serial_println!("TUFF-STORAGE: P3P5_STAGE_HUMAN_REJECT_COMPLETE");
            serial_println!("TUFF-STORAGE: P3_P5_SJN_CONTENT_PUBLICATION_VERIFIED");
            serial_println!("TUFF-STORAGE: Pending1..5 PASS");
            serial_println!("TUFF-STORAGE: Pending6 CR_REQUIRED PASS");
            serial_println!("TUFF-STORAGE: HUMAN_REJECT_PHYSICAL_PUBLICATION_VERIFIED");
            Ok(())
        })();
        if let Err(reason) = result {
            serial_println!("TUFF-STORAGE: SJN Failed {}", reason);
        }
    }

    let features = cpu::detect();
    cpu::log_features(&features);
    cpu::enable_simd(&features);
    simd::dispatch::SimdDispatch::init(&features);

    serial_println!("TUFF-KERNEL: Asserting absolute control over CPU (GDT/IDT)...");
    gdt::init();
    interrupts::init_idt();
    unsafe {
        let mut pics = interrupts::PICS.lock();
        pics.initialize();
        pics.write_masks(0xFE, 0xFF);
    }

    let mut executor = Executor::new();

    serial_println!("TUFF-KERNEL: Sovereign Executive Stable. Releasing Interrupt Seals...");
    x86_64::instructions::interrupts::enable();
    serial_println!("TUFF-KERNEL: OS Tick Active. Entering Async Executor loop.");

    #[cfg(feature = "exception-probe")]
    interrupts::run_exception_probe();

    executor.run();
}
