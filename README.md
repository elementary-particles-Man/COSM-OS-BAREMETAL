# TUFF-OS-BAREMETAL

## 概要
TUFF-OS-BAREMETAL は、TUFF-OS の主権を持つ最小限のカーネル・ベースラインです。
このリポジトリは、Linux ではなく、RADICAL でも LiveUSB でもありません。Rust によって記述された、スクラッチビルドのベアメタル・カーネル（TUFF-KERNEL）を提供します。

## カーネル機能
現在、以下の機能が実装またはアーキテクチャ・境界として定義されています。

- **UEFI Boot**: UEFI ローダー（TUFF-UEFI / TUFFboot.efi）からのハンドオフに対応。
- **All-Rust Kernel**: `no_std` および `no_main` 環境下で動作し、ターゲットは `x86_64-unknown-none` です。
- **Memory Management**: 物理メモリの初期化、ヒープ・ページ管理（PMM）、ページングの実装。
- **Security**: NX (No-Execute) ビットの有効化。
- **CPU Handling**: CPU 機能の検出、SIMD (AVX/SSE) 命令セットのハンドリングとポリシー管理。
- **System Internals**: GDT/IDT の再構築、PIC/Timer Tick による割り込み制御。
- **Async Execution**: 独自実装の非同期エグゼキュータによるタスク管理。
- **Hardware Abstraction**: 
  - PCI/PCIe バススキャン（境界定義）。
  - GPU および MMIO デバイスの検出。
  - VirtIO Block デバイスのパス（プロビジョナル）。
  - ZRAM レイヤ（プロビジョナル）。

## ディレクトリ構成
- `TUFF-KERNEL/`: カーネル本体のソースコード。
  - `src/arch/`: アーキテクチャ固有（x86_64）の実装。
  - `src/boot/`: ブート情報ハンドリング。
  - `src/memory/`: メモリ管理。
  - `src/scheduler/`: 非同期スケジューラ。
  - `src/storage/`: ストレージ・ブロックデバイス抽象化。
- `scripts/`: ビルドおよび衛生チェック用スクリプト。
- `docs/`: 技術仕様書およびステータスドキュメント。

## ビルド環境の要件
- **Rust Nightly**: `build-std` 機能を使用するため。
- **rust-src**: 標準ライブラリの再コンパイルに必要。
- **Target**: `x86_64-unknown-none` (linker script による制御)。
- **ツール**: OVMF (UEFI 実行用), QEMU (エミュレーション)。

## ビルド & テスト
```bash
cd TUFF-KERNEL
# コードフォーマットの確認
cargo fmt --check
# ビルドチェック
cargo check
```

または、ルートから以下のスクリプトを実行してください：
```bash
bash scripts/check-baremetal-baseline.sh
```

## 既知の制約と境界
- **QEMU-first**: 現時点では QEMU 環境での動作を優先して検証しています。
- **MMIO Mapping**: MMIO マッピングは暫定的な実装（Provisional）です。
- **Installer/Storage**: インストーラおよび高度なストレージ機能は、開発中の段階であり、ステージング状態です。
- **Hardware Support**: 実機ハードウェアでの完全な動作は保証されておらず、検証が必要です。
- **Persistence Policy**: 新しいパスでのビルド・テストが成功するまで、既存の動作パスを維持します。

## 開発ポリシー
Chrome/Chromium などのブラウザ実行環境は上位レイヤ（OS UX）の要件であり、ベアメタル・カーネルの直接的な責務には含まれません。本リポジトリは、その基盤となる堅牢なカーネルの提供に専念します。
