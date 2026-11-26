# COSM Rename Residual Name Audit

- Work ID: `COSM-ADMIN-RENAME-01`
- Compatibility Identifiers Preserved: 1
- Brand Leftovers: 72

## 1. Retained Compatibility Identifiers

- `elf_main.rs:165`: `serial_println!("TUFF-KERNEL: native ELF _start accepted BootInfo ABI v1.");`

## 2. Residual Branding / Mentions

- `elf_main.rs:128`: `"TUFF-KERNEL: NATIVE_BOOTSTRAP_STACK_OWNED guard=0x{:x}-0x{:x} bottom=0x{:x} top=0x{:x} rsp=0x{:x} size=65536",`
- `elf_main.rs:227`: `"TUFF-KERNEL: NATIVE_RUNTIME_STACK_OWNED guard=0x{:x}-0x{:x} bottom=0x{:x} top=0x{:x} rsp=0x{:x} size=65536",`
- `zram.rs:7`: `/// TUFF-OS の Unique Queue (UQ) やページキャッシュを透過的に圧縮・伸張する。`
- `zram.rs:47`: `"TUFF-COMMANDER [ZRAM]: Decompression error at block ID {}",`
- `zram.rs:57`: `serial_println!("TUFF-ZRAM: Pool is empty.");`
- `zram.rs:64`: `"TUFF-ZRAM STATS: {} blocks | Uncompressed: {} B | Compressed: {} B | Ratio: {}.{:02}x",`
- `zram.rs:76`: `"TUFF-COMMANDER [ZRAM-01]: Initializing Bare-metal Sovereign ZRAM Pool (LZ4-Flex)..."`
- `virtio_blk.rs:13`: `serial_println!("TUFF-COMMANDER [DISK-STUB]: VirtIO Block Device 0x{:x} installation is disabled/stubbed.", self.id_reg);`
- `serial.rs:59`: `// TUFF-COMMANDER: Global Serial access for emergency logging`
- `pci.rs:17`: `serial_println!("TUFF-COMMANDER [PCI-01]: Scanning PCIe Bus via Port I/O 0xCF8/0xCFC...");`
- `main.rs:32`: `serial_println!("--- TUFF-KERNEL SOVEREIGN REBIRTH (REFINED) ---");`
- `main.rs:36`: `serial_println!("TUFF-BOOT: Kernel-owned BootInfo boundary initialized (SKELETON).");`
- `main.rs:47`: `"TUFF-BOOT: Framebuffer captured at 0x{:x} (size {} bytes)",`
- `main.rs:53`: `serial_println!("TUFF-BOOT: GOP not found. Serial-only logging active.");`
- `main.rs:63`: `"TUFF-BOOT: Kernel image loaded at 0x{:x} (size {} bytes)",`
- `main.rs:68`: `serial_println!("TUFF-BOOT: FATAL: Failed to open LoadedImage protocol on image handle.");`
- `main.rs:83`: `serial_println!("TUFF-BOOT: Attempting to exit UEFI Boot Services...");`
- `main.rs:85`: `serial_println!("TUFF-BOOT: Successfully exited UEFI Boot Services.");`
- `main.rs:91`: `"TUFF-BOOT: FATAL: Memory map exceeds maximum descriptor capacity of {}.",`
- `main.rs:118`: `"TUFF-BOOT: Final memory map captured ({} descriptors copied to static buffer)",`
- `main.rs:130`: `serial_println!("\n[!!!] TUFF-KERNEL SOVEREIGN PANIC [!!!]");`
- `kernel_security.rs:3`: `/// TUFF-OS-BAREMETAL does not implement Linux ptrace, pidfd_getfd, ssh-keysign,`
- `kernel_security.rs:8`: `pub const SECRET_FD_EXPOSURE_BOUNDARY_ID: &str = "TUFF-KERNEL-SECRET-FD-BOUNDARY-2026";`
- `kernel_security.rs:53`: `"TUFF-KERNEL [SEC-01]: Secret FD boundary sealed for {} / {} class.",`
- `kernel_security.rs:58`: `"TUFF-KERNEL [SEC-01]: ptrace={}, pidfd_getfd={}, procfs_fd_alias={}, cross_process_fd_dup={}",`
- `kernel_security.rs:66`: `panic!("TUFF-KERNEL secret FD boundary is not sealed");`
- `virtio_blk_pci.rs:84`: `"TUFF-STORAGE [VIRTIO]: bus={} slot={} BAR=0x{:x} HOST-FEATURES=0x{:x} FLUSH_OK=true",`
- `virtio_blk_pci.rs:115`: `"TUFF-STORAGE [VIRTIO]: bus={} slot={} queue_size={} queue_phys=0x{:x} capacity_sectors={}",`
- `cse_storage_bridge.rs:62`: `/// Canonical StorageEffectiveMkBindingV1 contract from tuff-cse-core.`
- `cse_storage_bridge.rs:76`: `pub const DOMAIN: &'static [u8; 33] = b"TUFF-CSE-STORAGE-EFFECTIVE-MK-V1\0";`
