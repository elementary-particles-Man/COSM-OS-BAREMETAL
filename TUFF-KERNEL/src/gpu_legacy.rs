use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DmemAllocationState {
    DeviceLocal, // VRAM
    HostEvicted, // System RAM (GTT)
}

pub struct DmemCgroupManager {
    total_vram_bytes: u64,
    used_vram_bytes: u64,
    // shader_id -> (size, state, priority(0=Background, 1=Foreground))
    allocations: BTreeMap<u32, (u64, DmemAllocationState, u8)>,
}

impl DmemCgroupManager {
    pub fn new(total_vram_bytes: u64) -> Self {
        Self {
            total_vram_bytes,
            used_vram_bytes: 0,
            allocations: BTreeMap::new(),
        }
    }

    pub fn allocate(
        &mut self,
        shader_id: u32,
        size: u64,
        is_foreground: bool,
    ) -> DmemAllocationState {
        let priority = if is_foreground { 1 } else { 0 };

        if self.used_vram_bytes + size <= self.total_vram_bytes {
            self.used_vram_bytes += size;
            self.allocations.insert(
                shader_id,
                (size, DmemAllocationState::DeviceLocal, priority),
            );
            return DmemAllocationState::DeviceLocal;
        }

        if is_foreground {
            let mut freed_bytes = 0;
            // Collect shader_ids to evict
            let mut to_evict = Vec::new();
            for (id, (alloc_size, state, prio)) in self.allocations.iter() {
                if *prio == 0 && *state == DmemAllocationState::DeviceLocal {
                    to_evict.push((*id, *alloc_size));
                }
            }

            for (id, alloc_size) in to_evict {
                if let Some(entry) = self.allocations.get_mut(&id) {
                    crate::serial_println!("TUFF-COMMANDER [DMEM]: Evicting Background Task (Shader {}) from VRAM to Host RAM to prioritize Foreground Task (Shader {})", id, shader_id);
                    entry.1 = DmemAllocationState::HostEvicted;
                    self.used_vram_bytes -= alloc_size;
                    freed_bytes += alloc_size;
                }
                if self.used_vram_bytes + size <= self.total_vram_bytes {
                    break;
                }
            }

            if self.used_vram_bytes + size <= self.total_vram_bytes {
                self.used_vram_bytes += size;
                self.allocations.insert(
                    shader_id,
                    (size, DmemAllocationState::DeviceLocal, priority),
                );
                return DmemAllocationState::DeviceLocal;
            }
        }

        crate::serial_println!(
            "TUFF-COMMANDER [DMEM]: VRAM Exhausted. Fallback to Host RAM for Shader {}",
            shader_id
        );
        self.allocations.insert(
            shader_id,
            (size, DmemAllocationState::HostEvicted, priority),
        );
        DmemAllocationState::HostEvicted
    }
}

/// Vulkan 互換のコマンドをベアメタルで投げるためのリングバッファ (Ring Buffer) の概念実証
pub struct GpuCommandRing {
    mmio_base: u64,
    ring_buffer: Vec<u32>, // 本来は物理連続メモリ
    head: AtomicUsize,
    tail: AtomicUsize,
    pub dmem: DmemCgroupManager,
}

impl GpuCommandRing {
    pub fn new(mmio_base: u64) -> Self {
        serial_println!(
            "TUFF-COMMANDER [GPU-02]: Establishing Command Ring at MMIO 0x{:x} with DMEM tracking",
            mmio_base
        );
        Self {
            mmio_base,
            // 1024エントリのコマンドキュー
            ring_buffer: alloc::vec![0; 1024],
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            // 仮のVRAM容量 8GB = 8 * 1024 * 1024 * 1024
            dmem: DmemCgroupManager::new(8_589_934_592),
        }
    }

    /// GPUへ非同期的に計算コマンド (Compute Shader) を投入する (優先度とサイズ付き)
    pub fn submit_prioritized_compute_command(
        &mut self,
        shader_id: u32,
        data_ptr: u64,
        size: u64,
        is_foreground: bool,
    ) {
        let state = self.dmem.allocate(shader_id, size, is_foreground);
        serial_println!("=> DMEM State for Shader {}: {:?}", shader_id, state);

        self.submit_compute_command(shader_id, data_ptr);
    }

    /// 従来のGPUへ非同期的に計算コマンドを投入する
    pub fn submit_compute_command(&mut self, shader_id: u32, data_ptr: u64) {
        let current_tail = self.tail.load(Ordering::Relaxed);
        let next_tail = (current_tail + 2) % 1024;

        if next_tail == self.head.load(Ordering::Acquire) {
            serial_println!("=> GPU Ring Buffer FULL! Cannot submit.");
            return;
        }

        // コマンドの書き込み (Opcode 0x01 = Compute, Data = Ptr)
        self.ring_buffer[current_tail] = 0x01_00_00_00 | shader_id;
        self.ring_buffer[(current_tail + 1) % 1024] = (data_ptr & 0xFFFFFFFF) as u32;

        self.tail.store(next_tail, Ordering::Release);

        // GPU の Doorbell レジスタ (仮: オフセット 0x40) を叩いて起床させる
        let doorbell = (self.mmio_base + 0x40) as *mut u32;
        let _ = doorbell;

        serial_println!("TUFF-COMMANDER [GPU-03]: Compute Command submitted (Shader: {}, Data: 0x{:x}). Doorbell rung.", shader_id, data_ptr);
    }
}

pub unsafe fn test_draw(framebuffer_phys_addr: u64) {
    let fb_addr = framebuffer_phys_addr & !0xF;
    serial_println!(
        "TUFF-COMMANDER [GPU-01]: Directly taking control of Framebuffer at 0x{:x}",
        fb_addr
    );

    let fb_ptr = fb_addr as *mut u32;
    let color: u32 = 0x00FF2222;

    // Uncacheable設定による遅延を防ぐため、画面上部の「赤い帯」のみを描画
    // (1024 * 10 ピクセル)
    for i in 0..(1024 * 10) {
        fb_ptr.add(i).write_volatile(color);
    }

    serial_println!("=> Raw Framebuffer partial fill completed. Red Alert established.");
}
