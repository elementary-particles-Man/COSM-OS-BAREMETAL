# TUFF-KERNEL: All Rust BAREMETAL Architecture

## 理念 (Design Principles)
TUFF-KERNEL は、最初から All Rust BAREMETAL kernel として設計されます。Linux legacy や C kernel の前提を排除し、Rust の安全性を最大限に活用した次世代 OS カーネルを目指します。

## モジュール構造 (Module Layout)
- `boot`: UEFI ローダー (BOOT-TUFF) からのハンドオフと初期化情報の管理
- `arch/x86_64`: GDT/IDT/MSR/port I/O/interrupt/page-table 命令境界。`unsafe` はここへ集約する。
- `memory`: frame allocator、paging、heap、pressure、compression、zram を段階ごとに分離する。
- `cpu`: CPU 機能検出 (CPUID) と feature policy。実行可否は `simd` 側の gate へ渡す。
- `simd`: FPU/SIMD context management 実装までは dispatch policy のみ。AVX 命令を実行しない。
- `bus`: PCIe バス探索と MMIO 管理
- `gpu`: GPU ケーパビリティ境界のみ。Vulkan は runtime API として kernel 外に置く。
- `log`: シリアルポート (COM1) およびフレームバッファロガー
- `security`: kernel artifact identity と fault policy のみ。
- `scheduler`: 現段階は halt loop。timer/task switch は future boundary。

## Boot Hot Path
- `log::init`
- `boot::validate(BootInfo)`
- `cpu::features::detect`
- `simd::dispatch::policy_for` (policy only)
- `memory::BootMemoryPlan::from_boot_info` (plan only)
- `gpu::capability::discover_boundary_only` (no PCIe scan yet)
- `scheduler::halt_forever`

The boot hot path must not execute AVX/AVX2/AVX-512, initialize ZRAM, perform PCIe enumeration, or start Vulkan/runtime behavior.

## ZRAM / 圧縮メモリレイヤー
- **Role**: 物理メモリを節約するため、使用頻度の低いメモリページを圧縮して保持する。ブロックデバイス/スワップライクなインターフェースとして提供される。
- **Activation Order**: frame allocator -> paging -> heap -> pressure monitor -> ZRAM。
- **Compression**: `compression` モジュールにより software codec を先に固定する。外部 crate 追加は実装フェーズで別判断。
- **Pressure Policy**: `pressure` モジュールがシステム全体のメモリ使用率を監視し、しきい値を超えた場合に ZRAM へのページ退避（Eviction）を開始する。
- **SIMD Acceleration**: 圧縮・展開処理は SIMD (AVX2/AVX-512) により高速化可能だが、カーネルが FPU/SIMD コンテキストを完全に管理できるようになるまでソフトウェア実装のみを使用する。

## AVX/SIMD ポリシー
- **baseline**: x86_64 SSE2 は前提とする。
- **acceleration**: SSE4.2, AVX, AVX2, AVX-512 を使用するが、FPU/SIMD コンテキスト管理（XSAVE/XRSTOR）が完全に実装されるまでは実行パスに含めない。
- **dispatch**: `cpu::features` による検出に基づき、実行時に最適なプリミティブを選択するディスパッチャを実装する。

## GPU/Vulkan 境界
- **kernel role**: カーネルは PCIe 経由での GPU 発見、リソース (BAR) のマッピング、および基本フレームバッファの提供に専念する。
- **Vulkan implementation**: Vulkan 自体はカーネルネイティブではなく、ユーザー空間またはランタイム環境の API として設計する。カーネルは Vulkan 実行に必要な「境界（capability boundary）」のみを定義する。
- **runtime API**: Vulkan support は `runtime_vulkan_api_allowed` のような policy/capability として表現し、kernel 内に loader/driver stack を持ち込まない。

## ブートハンドオフ計画
- `BOOT-TUFF` から `BootInfo` 構造体を受け取る。
- UEFI memory map を Rust の安全なメモリ管理モデルに変換する。
- フレームバッファ情報を引き継ぎ、初期ログ出力を可能にする。

## 安全性境界 (Unsafe Boundary)
- `unsafe` コードは、低レイヤのレジスタアクセス、I/O 命令、ページテーブル操作などの境界モジュールに限定する。
- 公開 API は極力 Safe Rust で提供する。
- 現在許可する `unsafe` は `arch/x86_64` の `hlt`/port I/O と、Phase 1 SpinLock 内部の `UnsafeCell` のみに限定する。
- `static mut` は boot path/post-heap service ともに禁止し、ZRAM は heap 成立後に所有権付き device として生成する。

## フェーズ計画
- **Phase 1 (現在)**: アーキテクチャ設計、ソースレイアウトの構築、基本スタブの実装。
- **Phase 2**: 物理メモリ管理、シリアルロガーの実装、ブート情報の正常な受け取り。
- **Phase 3**: IDT/GDT、割り込み管理、例外ハンドリング。
- **Phase 4**: FPU/SIMD コンテキスト管理、SIMD 加速の有効化。
- **Phase 5**: PCIe 探索、GPU ケーパビリティ検出。

## 既知のブロッカー
- FPU/SIMD コンテキスト保存・復元ロジックの未実装。
- UEFI ローダー側のハンドオフ構造体の完全な同期。
