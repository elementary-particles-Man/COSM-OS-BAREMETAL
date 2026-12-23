# RustNT COSM PAL マッピング仕様

## 1. 概要

本書は、RustNT の `CosmPalAdapter<T>` が提供する論理操作 `CosmOp` と、将来の `TUFF-Call` 接続における対応関係を規定する。実機接続前の現行実装における不変条件、検証層、および残作業を明確化し、未決事項を断定しないことを目的とする。

## 2. 現在の RustNT ワークスペース構成

RustNT は `#![no_std] + alloc` のみを前提とし、標準ライブラリへの依存を禁止する。すべてのクレートは循環依存ゼロを維持し、依存方向は単方向とする。

| # | クレート | 責務 |
|---|----------|------|
| 1 | `rustnt-core` | 型・定数・エラー基底 |
| 2 | `rustnt-hal` | ハードウェア抽象層 |
| 3 | `rustnt-kernel` | スケジューラ・同期基盤 |
| 4 | `rustnt-exec` | プロセス・スレッド実行基盤 |
| 5 | `rustnt-objs` | NT オブジェクト管理 |
| 6 | `rustnt-ps` | プロセス空間管理 |
| 7 | `rustnt-mm` | メモリ管理 |
| 8 | `rustnt-io` | I/O サブシステム |
| 9 | `rustnt-net` | ネットワーク基盤 |
| 10 | `rustnt-fs` | ファイルシステム基盤 |
| 11 | `rustnt-se` | セキュリティ基盤 |
| 12 | `rustnt-sec` | アクセス制御・監査 |
| 13 | `rustnt-api` | NT API 互換層 |
| 14 | `rustnt-pal` | PAL 抽象・`CosmPalAdapter<T>` |
| 15 | `rustnt-cosm` | COSM 論理操作定義 |
| 16 | `rustnt-test` | テスト共通基盤 |
| 17 | `rustnt-cli` | 診断・起動ユーティリティ |

- 全 17 クレート
- `#![no_std] + alloc` のみ
- 循環依存ゼロ
- `std` 依存禁止

## 3. `CosmPalAdapter<T>` と `CosmOp` のマッピング

`CosmPalAdapter<T>` は、型パラメータ `T` によってバックエンドを切り替える。現行は `MockPal` のみを実装し、将来 `TUFF-Call` 接続時に同一の `CosmOp` インターフェースを維持する。

| `CosmOp` | 論理意味 | 現行実装 | 将来 `TUFF-Call` 接続時 |
|-----------|----------|----------|--------------------------|
| `Init` | 初期化 | `MockPal::init` | `TUFF-Call` 初期化呼び出し |
| `Open` | リソースオープン | `MockPal::open` | `TUFF-Call` オープン呼び出し |
| `Close` | リソースクローズ | `MockPal::close` | `TUFF-Call` クローズ呼び出し |
| `Read` | 読み取り | `MockPal::read` | `TUFF-Call` 読み取り呼び出し |
| `Write` | 書き込み | `MockPal::write` | `TUFF-Call` 書き込み呼び出し |
| `Ioctl` | 制御コマンド | `MockPal::ioctl` | `TUFF-Call` 制御呼び出し |
| `Query` | 状態問い合わせ | `MockPal::query` | `TUFF-Call` 問い合わせ呼び出し |
| `Flush` | 排他的フラッシュ | `MockPal::flush` | `TUFF-Call` フラッシュ呼び出し |
| `Sync` | 同期 | `MockPal::sync` | `TUFF-Call` 同期呼び出し |
| `Shutdown` | 終了 | `MockPal::shutdown` | `TUFF-Call` 終了呼び出し |

### OPEN 事項

- `TUFF-Call` の wire opcode は未決であり、本書では断定しない。
- `CosmOp` と wire opcode の 1:1 対応は、実 `TUFF-Call` ABI 確定後に別途定義する。
- wire 形式、エンディアン、エラーコード変換は未決とする。

## 4. 達成済み不変条件

| ID | 不変条件 |
|----|----------|
| I1 | `#![no_std] + alloc` のみで動作する |
| I2 | 循環依存が発生しない |
| I3 | `CosmOp` の意味はバックエンドによらず不変である |
| I4 | `MockPal` における状態遷移は決定的である |
| I5 | エラーは型安全に伝播し、暗黙変換しない |
| I6 | リソースリークが発生しない |
| I7 | 同期操作はデッドロックを誘発しない |
| I8 | 境界条件を逸脱する入力を拒否する |
| I9 | 検証層は独立して実行可能である |
| I10 | 実機接続前に `MockPal` で全 `CosmOp` を検証できる |

## 5. 検証層

| 層 | 内容 |
|----|------|
| `MockPal` | `CosmPalAdapter<T>` の決定的テストバックエンド |
| 単体テスト | 各 `CosmOp` の入出力・エラー伝播を検証 |
| 統合 E2E | クレート横断の起動から終了までのシナリオを検証 |

## 6. 実機接続に向けた残作業

| ID | 残作業 |
|----|--------|
| O1 | 実 `TUFF-Call` ABI の確定 |
| O2 | wire opcode の確定と `CosmOp` マッピングの定義 |
| O3 | 隔離・独立復旧機構の実装 |
| O4 | Windows build profile の整備 |
| O5 | Xwin 実 API 接続 |
| O6 | QEMU 試験環境の構築 |
| O7 | 実機試験手順の策定 |
| O8 | 障害注入・復旧試験の実施 |

## 7. 適用範囲

本書は、実 `TUFF-Call` ABI 確定前の設計凍結範囲を定義する。O1〜O8 が完了するまで、wire opcode および実機接続に関する断定的な記述を行わない。
