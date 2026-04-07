use log::info;

pub unsafe fn test_draw(framebuffer_phys_addr: u64) {
    // BARアドレスからフラグ（下位4ビット）を除去
    let fb_addr = framebuffer_phys_addr & !0xF;
    
    info!("TUFF-COMMANDER [GPU-01]: Directly taking control of Framebuffer at 0x{:x}", fb_addr);

    // QEMU std-vga / VBE のデフォルト解像度を想定 (通常 UEFI GOP が設定済み)
    // 1024x768 x 4bytes (32bpp) 程度の領域を塗りつぶす
    let fb_ptr = fb_addr as *mut u32;
    
    // TUFF-OS Deep Red: 0x00FF3333 (BGRX または RGBX)
    let color: u32 = 0x00FF2222; 
    
    // 1024 * 768 ピクセルを塗りつぶし
    // 本来は GOP から解像度とピッチを取得すべきだが、ベアメタル支配のテストとして
    // 最初の 2MB 分（524288ピクセル）を強制的に埋める
    for i in 0..(1024 * 768) {
        // 直接書き込み。ページテーブルでアイデンティティマッピングされているため有効。
        fb_ptr.add(i).write_volatile(color);
    }

    info!("TUFF-COMMANDER [GPU-02]: Raw Framebuffer fill completed. Red Alert established.");
}
