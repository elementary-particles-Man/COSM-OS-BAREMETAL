use crate::memory;
use core::arch::asm;
use log::info;

/// ページテーブルのエントリ属性
const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const HUGE_PAGE: u64 = 1 << 7; // PD（Level 2）で 2MB ページを指定する場合

pub unsafe fn init_paging() {
    info!("TUFF-COMMANDER [PAG-01]: Constructing Level 4 Page Tables...");

    // 1. PML4 (Level 4) テーブルの確保と初期化
    let pml4_phys = memory::allocate_page().expect("Failed to allocate PML4 table");
    let pml4 = pml4_phys as *mut u64;
    for i in 0..512 { *pml4.add(i) = 0; }

    // 2. 最初の 4GB をアイデンティティマッピング (1:1)
    // PDPT (Level 3) の確保
    let pdpt_phys = memory::allocate_page().expect("Failed to allocate PDPT");
    let pdpt = pdpt_phys as *mut u64;
    for i in 0..512 { *pdpt.add(i) = 0; }

    // PML4[0] に PDPT を接続 (Present + Writable)
    *pml4.add(0) = pdpt_phys | PRESENT | WRITABLE;

    // 4GB 分のマッピング (4つの PDPT エントリ × 512個の 2MB ページ)
    for pdpt_idx in 0..4 {
        let pd_phys = memory::allocate_page().expect("Failed to allocate PD");
        let pd = pd_phys as *mut u64;
        for i in 0..512 { *pd.add(i) = 0; }

        // PDPT に PD を接続
        *pdpt.add(pdpt_idx) = pd_phys | PRESENT | WRITABLE;

        // PD の各エントリを 2MB Huge Page として物理メモリに直接接続
        for pd_idx in 0..512 {
            let phys_addr = (pdpt_idx as u64 * 1024 * 1024 * 1024) + (pd_idx as u64 * 2 * 1024 * 1024);
            // Present + Writable + HugePage
            *pd.add(pd_idx) = phys_addr | PRESENT | WRITABLE | HUGE_PAGE;
        }
    }

    info!("=> Paging: Identity mapped 4GB physical memory via 2MB Huge Pages.");

    // 3. 支配の執行 (CR3 レジスタへのロード)
    // これにより、UEFIのページテーブルから TUFF-OS 自前のページテーブルへ切り替わる
    asm!("mov cr3, {}", in(reg) pml4_phys);

    info!("TUFF-COMMANDER [PAG-02]: Page Table successfully switched to TUFF-KERNEL Native!");
}
