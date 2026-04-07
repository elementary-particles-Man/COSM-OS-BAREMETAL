#![no_std]
#![no_main]

extern crate alloc;

use uefi::prelude::*;
use core::arch::asm;
use log::{info, warn};

/// CPUのCR4およびXCR0レジスタを設定し、SSEとAVXを有効化します
unsafe fn enable_avx() {
    let mut cr4: usize;
    
    // CR4の読み出し
    asm!("mov {}, cr4", out(reg) cr4);
    
    // bit 9: OSFXSR (OS supports FXSAVE/FXRSTOR)
    // bit 10: OSXMMEXCPT (OS supports Unmasked SIMD FP Exceptions)
    // bit 18: OSXSAVE (XSAVE/XRSTOR enabled)
    cr4 |= (1 << 9) | (1 << 10) | (1 << 18);
    
    // CR4の書き込み
    asm!("mov cr4, {}", in(reg) cr4);
    
    // XCR0の設定 (SSEとAVXの状態保存を許可)
    // bit 0: x87 (MUST be 1), bit 1: SSE, bit 2: AVX
    let xcr0: u64 = 0b111; 
    let ecx: u32 = 0;      // XCR0 index
    let eax: u32 = (xcr0 & 0xFFFFFFFF) as u32;
    let edx: u32 = (xcr0 >> 32) as u32;
    
    asm!(
        "xsetbv",
        in("ecx") ecx,
        in("eax") eax,
        in("edx") edx,
    );
}

// PCI構成空間のヘッダを読み取る
unsafe fn read_pci_config(bus: u8, slot: u8, func: u8, offset: u8) -> u32 {
    let address = 0x80000000 | ((bus as u32) << 16) | ((slot as u32) << 11) | ((func as u32) << 8) | (offset as u32 & 0xFC);
    // Legacy Port I/O (0xCF8 / 0xCFC)
    asm!("out dx, eax", in("dx") 0xCF8_u16, in("eax") address);
    let mut data: u32;
    asm!("in eax, dx", out("eax") data, in("dx") 0xCFC_u16);
    data
}

mod memory;
mod paging;
mod gpu;

#[entry]
fn main(image_handle: Handle, mut system_table: SystemTable<Boot>) -> Status {
    uefi_services::init(&mut system_table).unwrap();
    info!("===============================================");
    info!("  TUFF-KERNEL: Bare-metal Rebirth Starting...  ");
    info!("===============================================");

    // 0. メモリ空間の把握と支配
    memory::inspect_memory_map(&system_table);
    memory::init_pmm(&system_table);
    
    // 仮想メモリページングの初期化
    unsafe {
        paging::init_paging();
    }
    
    if let Some(phys_addr) = memory::allocate_page() {
        info!("TUFF-COMMANDER [MEM-03]: Successfully allocated 4KB physical page at 0x{:x}", phys_addr);
    }

    // 1. AVXの有効化とテスト
    info!("TUFF-KERNEL: Enabling AVX via CR4 & XCR0...");
    unsafe {
        // 注: 実際のベアメタルではCPUIDでXSAVE/AVXのサポートを確認する処理が推奨されます
        enable_avx();
    }
    info!("TUFF-KERNEL: AVX enabled successfully!");

    // AVX命令（YMMレジスタの使用）が正しく動くかテスト (vzeroall)
    // AVXが有効化されていないとここで #UD が出ます
    unsafe {
        asm!("vzeroall");
    }
    info!("TUFF-KERNEL: AVX `vzeroall` test passed without #UD!");

    // 2. PCIeバスのGPUスキャン
    info!("TUFF-KERNEL: Scanning PCI bus for Display Controllers (GPU)...");
    let mut found_gpu = false;

    // バス: 0〜255、スロット: 0〜31、機能: 0〜7 を総当たり
    for bus in 0..=255 {
        for slot in 0..=31 {
            let vendor_id = unsafe { read_pci_config(bus, slot, 0, 0) & 0xFFFF };
            if vendor_id == 0xFFFF { continue; } // デバイスなし
            
            for func in 0..=7 {
                let id_reg = unsafe { read_pci_config(bus, slot, func, 0) };
                if (id_reg & 0xFFFF) == 0xFFFF { continue; }
                
                let class_reg = unsafe { read_pci_config(bus, slot, func, 0x08) };
                let class = (class_reg >> 24) & 0xFF;
                let subclass = (class_reg >> 16) & 0xFF;
                
                // Class 0x03 はディスプレイコントローラ
                if class == 0x03 {
                    found_gpu = true;
                    let vendor = id_reg & 0xFFFF;
                    let device = (id_reg >> 16) & 0xFFFF;
                    
                    info!("=> GPU Found at {:02x}:{:02x}.{}", bus, slot, func);
                    info!("   Vendor ID: 0x{:04x}, Device ID: 0x{:04x}", vendor, device);
                    info!("   Class: 0x{:02x}, Subclass: 0x{:02x}", class, subclass);
                    
                    // BAR0 〜 BAR5 の読み取り
                    let bar0 = unsafe { read_pci_config(bus, slot, func, 0x10) };
                    let bar1 = unsafe { read_pci_config(bus, slot, func, 0x14) };
                    let bar2 = unsafe { read_pci_config(bus, slot, func, 0x18) };
                    let bar3 = unsafe { read_pci_config(bus, slot, func, 0x1C) };
                    let bar4 = unsafe { read_pci_config(bus, slot, func, 0x20) };
                    let bar5 = unsafe { read_pci_config(bus, slot, func, 0x24) };
                    
                    info!("   BAR0: 0x{:08x}", bar0);
                    info!("   BAR1: 0x{:08x}", bar1);
                    info!("   BAR2: 0x{:08x}", bar2);
                    info!("   BAR3: 0x{:08x}", bar3);
                    info!("   BAR4: 0x{:08x}", bar4);
                    info!("   BAR5: 0x{:08x}", bar5);

                    // TUFF-COMMANDER: Execute Raw Drawing to Framebuffer
                    unsafe {
                        gpu::test_draw(bar0 as u64);
                    }
                }
            }
        }
    }

    if !found_gpu {
        warn!("TUFF-KERNEL: No GPU found on PCI bus.");
    } else {
        info!("TUFF-KERNEL: GPU scan completed.");
    }

    info!("TUFF-KERNEL: PoC completed successfully.");
    info!("TUFF-KERNEL: System halting in 10 seconds...");

    // 10秒待機
    system_table.boot_services().stall(10_000_000);

    // シャットダウン
    system_table.runtime_services().reset(
        uefi::table::runtime::ResetType::SHUTDOWN,
        uefi::Status::SUCCESS,
        None
    )
}
