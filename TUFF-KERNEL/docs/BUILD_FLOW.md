# TUFF-KERNEL Build Flow

TUFF-BAREMETAL (All Rust kernel) のソースコードから実行バイナリ、および UEFI ブートに至るまでのフローを定義します。

## ビルド・実行フロー図

```mermaid
graph TD
    A[1. Rust Source: main.rs] --> B[2. cargo build]
    B -->|target: x86_64-unknown-none| C[3. Linker: kernel.ld]
    C --> D[4. Kernel Artifact: tuff-kernel]
    D --> E[5. Artifact Rename/Copy: TUFF-BAREMETAL-rust.elf]
    E --> F[6. TUFFboot handoff: TUFFboot.efi loads ELF]
    F --> G[7. BootInfo: MemoryMap / Framebuffer / Cmdline]
    G --> H[8. Kernel Entry: _start]
    H --> I[9. Early Boot Hot Path: Serial / BootInfo validation / CPU feature policy]
    I --> J[10. Memory Foundation: Frame allocator]
    J --> K[11. Paging Foundation]
    K --> L[12. Kernel Heap]
    L --> M[13. Post-Heap Services: pressure monitor / ZRAM software codec]
    M --> N[14. Optional Acceleration: SIMD dispatch after context management]
```

## 詳細プロセス

1.  **Rust Source**: `TUFF-OS-BAREMETAL/TUFF-KERNEL/src/main.rs` を核とする純粋 Rust 実装。
2.  **cargo build**: `x86_64-unknown-none` ターゲットを指定。`no_std`, `no_main` 環境でコンパイル。
3.  **Linker**: `linker/kernel.ld` により、1MB 境界以降にセクションを配置。
4.  **Kernel Artifact**: ビルド生成物としての ELF バイナリ。
5.  **Artifact Rename/Copy**: `BOOT-TUFF/out/TUFF-BAREMETAL-rust.elf` として配置。
6.  **TUFFboot handoff**: `TUFFboot.efi` が ELF を解析し、メモリ上にロード。
7.  **BootInfo**: UEFI から取得したシステム情報を `BootInfo` 構造体に詰め込み、カーネルへ渡す。
8.  **Kernel Entry**: カーネルの `_start` 関数が呼び出される。
9.  **Early Boot Hot Path**: COM1 シリアル、`BootInfo` 形状確認、CPUID feature policy のみ。AVX 命令、ZRAM、PCIe/GPU scan は実行しない。
10. **Frame Allocator**: UEFI memory map を読み、利用可能な物理フレーム境界を確定する。
11. **Paging Foundation**: ページテーブル操作を `arch/x86_64` の unsafe boundary に閉じ込めて仮想メモリを成立させる。
12. **Kernel Heap**: paging 後に allocator を有効化する。
13. **Post-Heap Services**: pressure monitor と ZRAM software codec を heap/paging 成立後に起動する。
14. **Optional Acceleration**: `XSAVE/XRSTOR` 管理と task switch 保存復元が整った後だけ SIMD (AVX 等) による高速化パスを有効化する。

## ZRAM サブシステム配置

```text
TUFF-KERNEL
└── memory
    ├── physical frame allocator (frame.rs)
    ├── virtual memory manager (paging.rs)
    ├── kernel heap (heap.rs)
    ├── compression (compression.rs)
    │   ├── zstd/lz4 policy
    │   └── compressed page codec
    ├── zram (zram.rs)
    │   ├── compressed RAM block device
    │   └── swap-like interface
    └── pressure (pressure.rs)
        └── memory pressure policy
```

## 既知の制約とブロッカー
- **rust-src**: 現ビルド環境では `build-std` に必要な `rust-src` が不足しているため、完全なアーティファクト生成には手動での環境整備が必要。
- **FPU/SIMD Context**: ZRAM での AVX2/AVX-512 加速を行う前に、レジスタの保存・復元処理を確実に実装する必要がある。

## Build Commands

- **Canonical Build (Debug)**: `TUFF-OS-BAREMETAL/TUFF-KERNEL/scripts/build-kernel.sh`
- **Release Build**: `BUILD_PROFILE=release TUFF-OS-BAREMETAL/TUFF-KERNEL/scripts/build-kernel.sh`

## Output Artifact
- **Path**: `BOOT-TUFF/out/TUFF-BAREMETAL-rust.elf`

## Build Check Contract

- Use `TUFF-OS-BAREMETAL/TUFF-KERNEL/scripts/check-build-env.sh` before `cargo check`.
- The script only inspects local `rustc`, `cargo`, and `rust-src`; it never downloads dependencies.
- If `rust-src` is absent, `cargo check` with `build-std` is considered blocked rather than failed implementation work.
