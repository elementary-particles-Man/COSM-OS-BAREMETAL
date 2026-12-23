# WinRust 互換性マトリクス — RustNT 実測調査レポート

- **調査対象**: `https://github.com/HuhDept/WinRust`
- **参照リポジトリ**: `/mnt/thpdoc/Develop/BRANCH/WinRust-ref`（shallow clone）
- **ワークスペース構成**: 18 メンバー
  - `common`, `ReShell`, `topbar`, `rtaskmgr-win32`, `rs-du`, `rust-explorer`, `rs-shell`, `rs-wallpaper`, `wiztree`, `photoview`, `debloat`, `purge`, `rust-settings`, `rust-shortcuts`, `wintools`, `oxid-settings`, `winrust-sign`
- **調査方法**: 静的スキャン（ソースコード内 Win32 API 呼び出し・DLL インポートの実測集計）
- **本レポートの性格**: 宣伝文ではなく、RustNT 側の未実装を隠さない現状報告

---

## 1. 実測 Top Win32 API ランキング

今回のスキャンで実際に取得した件数。推測・補完ではない。

| 順位 | API | 件数 |
|---|---|---|
| 1 | `SelectObject` | 685 |
| 2 | `InvalidateRect` | 455 |
| 3 | `DeleteObject` | 289 |
| 4 | `PostMessageW` | 172 |
| 5 | `SendMessageW` | 153 |
| 6 | `GetClientRect` | 140 |
| 7 | `KillTimer` | 124 |
| 8 | `SetTimer` | 123 |
| 9 | `ShowWindow` | 120 |
| 10 | `IsWindowVisible` | 118 |
| 11 | `DefWindowProcW` | 115 |
| 12 | `CreateWindowExW` | 110 |
| 13 | `DeleteDC` | 108 |
| 14 | `CloseHandle` | 107 |
| 15 | `SetWindowPos` | 104 |
| 16 | `DestroyWindow` | 103 |
| 17 | `GetModuleHandleW` | 98 |
| 18 | `CreateCompatibleDC` | 92 |
| 19 | `GetWindowRect` | 81 |
| 20 | `GetForegroundWindow` | 72 |
| 21 | `CreateSolidBrush` | 70 |
| 22 | `GetWindowThreadProcessId` | 69 |
| 23 | `IsIconic` | 67 |
| 24 | `IsWindow` | 65 |
| 25 | `GetSystemMetrics` | 65 |
| 26 | `ReleaseDC` | 64 |
| 27 | `GetCursorPos` | 62 |
| 28 | `RegisterClassW` | 60 |
| 29 | `GetDC` | 59 |
| 30 | `GetMonitorInfoW` | 58 |
| 31 | `SetFocus` | 58 |
| 32 | `FillRect` | 57 |
| 33 | `SetBkMode` | 57 |
| 34 | `EndPaint` | 56 |
| 35 | `DrawTextW` | 55 |
| 36 | `LoadCursorW` | 55 |
| 37 | `CoInitializeEx` | 52 |
| 38 | `BitBlt` | 52 |
| 39 | `CreateFontW` | 48 |
| 40 | `CreateCompatibleBitmap` | 47 |

### 所見

- 上位は GDI 描画・ウィンドウライフサイクル・タイマーが支配的である。
- `SelectObject` / `DeleteObject` / `InvalidateRect` の高頻度は、WinRust が GDI ベースの即時描画 UI を中心に構築されていることを示す。
- `PostMessageW` / `SendMessageW` / `DefWindowProcW` の多さは、標準的な Win32 メッセージループ前提である。

---

## 2. 依存 DLL 上位

| DLL | 用途傾向 |
|---|---|
| `user32.dll` | ウィンドウ・メッセージ・タイマ・入力 |
| `gdi32.dll` | GDI 描画・DC・ブラシ・フォント |
| `kernel32.dll` | ハンドル・モジュール・ファイル・同期 |
| `shell32.dll` | シェル統合・アイコン・フォルダ操作 |
| `shlwapi.dll` | 文字列・パス・シェル補助 |
| `uxtheme.dll` | テーマ描画 |
| `comctl32.dll` | 共通コントロール |
| `d2d1.dll` | Direct2D |
| `dwrite.dll` | DirectWrite |
| `d3d12.dll` | Direct3D 12 |
| `mfplay.dll` | Media Foundation |
| `wlanapi.dll` | Wi-Fi |
| `powrprof.dll` | 電源管理 |

---

## 3. RustNT 側の対応状況

凡例: `IMPLEMENTED` = 実装済み / `PARTIAL` = 一部のみ / `PLANNED` = 未実装・別フェーズ

### 3.1 GUI サブシステム

| 対象 | 状態 | 内容 |
|---|---|---|
| `rustnt-win32::Win32Gui` / `winrust_shell` | `PARTIAL` | window lifecycle、class registry、`ShowWindow`、`SetWindowPos`、`GetClientRect` / `GetWindowRect`、Timer、`InvalidateRect`、GDI DC / Brush / `SelectObject` / `DeleteObject` |
| `CreateWindowExW` / `RegisterClassW` / `DefWindowProcW` | `PARTIAL` | 基本的なウィンドウ生成・クラス登録・デフォルト処理は対応。完全な Win32 互換は未達 |
| `PostMessageW` / `SendMessageW` | `PARTIAL` | メッセージキュー基本動作。同期・再入・完全なウィンドウプロシージャ互換は要検証 |
| `GetDC` / `ReleaseDC` / `DeleteDC` / `CreateCompatibleDC` / `BitBlt` / `FillRect` / `DrawTextW` | `PARTIAL` | GDI 基本描画は実装。フォント・クリッピング・高度な描画は未完 |
| `GetSystemMetrics` / `GetMonitorInfoW` / `GetCursorPos` / `GetForegroundWindow` | `PARTIAL` | 主要クエリのみ。モニタ列挙の完全性は未検証 |
| `IsWindow` / `IsWindowVisible` / `IsIconic` / `SetFocus` | `PARTIAL` | 状態クエリ・フォーカス基本処理 |

### 3.2 コア Win32 サブシステム

| 対象 | 状態 | 内容 |
|---|---|---|
| `rustnt-win32::Win32Context` / `Win32FileSystem` | `PARTIAL` | `CloseHandle`、`GetModuleHandle` / `GetProcAddress`（API-set 経由）、File I/O、IOCP、Registry、Sync、VM |
| `kernel32.dll` 基本 API | `PARTIAL` | ハンドル管理・モジュール解決・ファイル I/O の基盤。完全互換ではない |

### 3.3 未実装（別フェーズ）

| 対象 | 状態 | 方針 |
|---|---|---|
| COM / WinRT | `PLANNED` | `STATUS_NOT_IMPLEMENTED` を維持 |
| Direct2D (`d2d1.dll`) | `PLANNED` | `STATUS_NOT_IMPLEMENTED` を維持 |
| DirectWrite (`dwrite.dll`) | `PLANNED` | `STATUS_NOT_IMPLEMENTED` を維持 |
| Direct3D 12 (`d3d12.dll`) | `PLANNED` | `STATUS_NOT_IMPLEMENTED` を維持 |
| Media Foundation (`mfplay.dll`) | `PLANNED` | `STATUS_NOT_IMPLEMENTED` を維持 |
| Shell32 (`shell32.dll`) | `PLANNED` | `STATUS_NOT_IMPLEMENTED` を維持 |
| `CoInitializeEx` 等 COM 初期化 | `PLANNED` | COM フェーズまで未対応 |

> **注意**: 上記は実装済みと偽装しない。WinRust の全機能を起動できる状態ではない。

---

## 4. WinRust 起動に向けた次の実装順序

軽量アプリから段階的に実行試験し、失敗箇所を切り分ける。

1. **`ReShell` / `topbar`** — ウィンドウ生成・タイマ・GDI 描画の最小検証
2. **`rust-explorer`** — ファイル列挙・ウィンドウ管理・基本 UI の検証
3. **`rs-shell` / `rs-wallpaper`** — シェル統合・描画パイプラインの検証
4. **`rtaskmgr-win32` / `wiztree` / `rs-du`** — プロセス・ディスク情報取得の検証
5. **`rust-settings` / `oxid-settings` / `debloat` / `purge`** — Registry・設定 API の検証
6. **`photoview` / `wintools` / `rust-shortcuts`** — 高度な描画・メディア・ショートカット機能（COM / Direct2D / DirectWrite 依存のため後段）

各段階で `STATUS_NOT_IMPLEMENTED` が発生した場合は、該当 DLL / API を切り分けて記録し、次フェーズの優先度を決定する。

---

## 結論

- WinRust は GDI + Win32 メッセージループ中心の構成であり、RustNT の現行 `Win32Gui` / `Win32Context` で部分的に到達可能な領域が存在する。
- 一方で COM / WinRT / Direct2D / DirectWrite / D3D12 / MediaFoundation / Shell32 は未実装であり、現時点で WinRust 全体を完全実行できる状態ではない。
- 次の焦点は、軽量アプリ（`ReShell`、`topbar`、`rust-explorer`）の実行試験による実測フィードバックループの構築である。
