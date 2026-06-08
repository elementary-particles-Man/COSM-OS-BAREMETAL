# TUFF-OS-BAREMETAL Current Status (2026-05-01)

## サブシステム別実装ステータス

| サブシステム | 現在の状態 | エビデンス / ファイル | リスク | 次の完了条件 |
| :--- | :--- | :--- | :--- | :--- |
| **Memory Management** | Hardened | `src/memory/mod.rs` | 物理メモリマップの多様性 | 各種 UEFI 環境での PMM 安定化 |
| **Paging / NX** | Hardened | `src/memory/paging.rs` | 巨大ページ設定の不整合 | NX ビットの全領域監査 |
| **CPU Feature / SIMD** | Hardened | `src/cpu/`, `src/simd/` | 命令セットの不一致 | ポリシーベースのディスパッチ完了 |
| **GDT / IDT / PIC** | 実装済み | `src/arch/` | 割り込み競合 | NMI/例外ハンドリングの強化 |
| **Timer / Tick** | Hardened | `src/arch/pic.rs`, `src/cpu/state.rs` | 高精度タイマーの欠如 | HPET/APIC タイマーへの移行 |
| **Async Executor** | Hardened | `src/scheduler/` | タスクスタックの枯渇 | スケジューリング・アルゴリズムの最適化 |
| **PCI / PCIe** | Inventory baseline | `src/bus/pcie.rs` | バススキャンの未完了 | 実デバイスの列挙成功 |
| **GPU Command Ring** | Demo-gated | `src/gpu/` | ハードウェア依存性 | MMIO ベースのレジスタアクセス確立 |
| **VirtIO Block** | Provisional | `src/storage/` | ドライバ未実装 | ブロック読み書きの初期実装 |
| **ZRAM** | Provisional | `src/memory/zram.rs` | 圧縮アルゴリズムの選定 | スワップバックエンドとしての統合 |
| **Build / Run Scripts** | 実装済み | `scripts/`, `Cargo.toml` | ツールチェーン依存 | CI 環境での自動ビルド成功 |

## Full Tune Baseline (Hardenization Summary)

| サブシステム | 硬化ステータス | 内容 |
| :--- | :--- | :--- |
| **Runtime Control** | Hardened | `log/_print` からの `unwrap()` 除去、フェイルクローズ指向の設計。 |
| **Memory/PMM** | Hardened | `BootMemoryPlan` におけるアライメントおよびオーバーフローチェックの実装。 |
| **Paging** | Hardened | ページングフラグ定数の定義と属性（Code/Data/MMIO）の明文化。 |
| **CPU/SIMD** | Hardened | `CpuState` による SIMD 割り込みの安全性ゲート実装。 |
| **GPU/PCI** | Hardened | `ENABLE_GPU_DEMO_WRITE` による安全なデバイス書き込み制限。 |
| **Storage/ZRAM** | Provisional | インターフェース境界の明確化と暫定実装のログ対応。 |

## 補足事項
- **Provisional**: 境界インターフェースは定義されているが、バックエンドの実装がプレースホルダである項目。
- **Hardened**: 実行時の安全性チェックや、不正な状態でのパニック回避ロジックが組み込まれた項目。
- **Demo-gated**: 安全性が確認されるまで、デモ的な書き込み機能がデフォルトで無効化されている項目。
- **Hardware-Ready**: 実機テストは未実施であり、現在は QEMU (x86_64) を主な検証対象としている。

## UEFI 分離チェック (UEFI Separation Check)

TUFF-OS-BAREMETAL は、TUFF-UEFI から完全に分離されていることを確認済みです。
(詳細は以前のセクションを参照)
