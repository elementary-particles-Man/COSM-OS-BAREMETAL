# RustNT XwinAdapter と COSM-Xwin(Waybroker) 実 API の照合

## 調査対象

- リポジトリ: `/mnt/thpdoc/Develop/TUFF-Xwin`（origin = `elementary-particles-Man/COSM-Xwin`、branch `feature/wayland-client-broadcast-supervisor`、HEAD `80c6d9c`）。静読のみ・実行なし。
- 構成: crates = `displayd`, `compd`, `waylandd`, `lockd`, `sessiond`, `watchdog`, `waybroker-common`, `wayland-wire`, `wayland-wire-harness`, `vulkan-backend`, `xwin-sec`。`LeyerX11` / `x11bridge` あり。
- 責務境界（`docs/api-boundary.md`）:
  - `displayd`: DRM/KMS・出力・入力・seat/VT を所有するがポリシー無し。
  - `waylandd`: クライアント寿命・surface/buffer 寿命・clipboard を持つがシーンポリシー無し。
  - `compd`: シーンポリシー（配置・フォーカス）を持つがハード所有無し。
- IPC（`docs/ipc-format.md`）: ローカル Unix socket、JSON、1行1メッセージ。Envelope = `source` / `destination` / `kind`。大きなバッファ・GPUハンドル・入力デバイスfdは帯域外。
- `DisplayCommand`（`waybroker-common/src/ipc.rs`）: `GetLiveness`, `GetReadiness`, `EnumerateOutputs`, `ConfigureOutput`, `SetMode`, `CommitScene{target, focus, selection, surfaces: Vec<SurfaceSnapshot>, pixel_payloads: Vec<PixelTransportPayload>, scene_epoch, scene_generation}`, `ReconcileScene`, `AdvancePresentation`, `CompletePresentation`, `GetSceneSnapshot`, `CaptureOutput`, `StartRecord` / `StopRecord`, `SecureBlank`, `SetPointerConstraints`, `GetPresentationFeedback`, `ResumeBegin`。
- `DisplayEvent`: `SceneCommitted{commit_id, publication}`, `FramePresented{commit_id, timestamp, refresh_ns, seq, flags}`, `PresentationSkipped`, `Rejected{reason}` 等。
- `SurfaceSnapshot`: `id: String`, `app_id: String`, `placement{x, y, width, height, z, visible}`, `buffer_handle`, `buffer_generation`, `damage_rects`, `pixel_transport(handle)`, `layer_class`, `creation_sequence`。
- `PixelTransportPayload`: `handle{client_id, surface_id: String, buffer_generation, scene_generation}`, `pixels: Vec<u8>`, `width`, `height`, `stride`, `format: u32`。`format` 値は WL_SHM 準拠: `0 = ARGB8888`, `1 = XRGB8888`。`displayd` は出力フレームバッファに `XRGB8888` を要求。古い世代（`StaleGeneration`）は拒否。
- Windows / RustNT / HWND / Win32 への言及は Xwin リポジトリ内に存在しない（grep 結果ゼロ）。入力イベントの配送経路は `DisplayEvent` 列挙に無く、未確認。

## RustNT 側の現状

- `crates/xwin_bridge` の `XwinAdapter` trait: `create_surface(WindowRect) -> SurfaceId(u64)`, `destroy_surface(SurfaceId)`, `present(SurfaceId)`。`MockXwinAdapter` のみ。`WindowRect{x, y, width, height}`。
- `crates/win32` の `Win32Gui` / `WinRustShellSurface` はこの trait 越しにのみ描画。

## 1. 結論

- Xwin は Wayland 系ブローカーで Windows 概念を持たない。
- RustNT は HWND → Xwin surface の写像を持つ側。
- 契約の正本は Xwin。

## 2. 不一致表（RustNT の現 trait vs Xwin 実 API）

| 観点 | RustNT 現 trait | Xwin 実 API | 不一致 |
|---|---|---|---|
| surface ID 型 | `SurfaceId(u64)` | `id: String`（`SurfaceSnapshot` / `PixelTransportPayload.handle.surface_id`） | 型が異なる |
| present の意味 | 単純 `present(SurfaceId)` | `CommitScene` + `scene_generation` + `pixel_payload` + `commit_id` 応答 | 意味・粒度が異なる |
| ピクセル引き渡し | 無し | `PixelTransportPayload{pixels: Vec<u8>, width, height, stride, format}` | RustNT 側に無い |
| 世代 | 無し | `buffer_generation` / `scene_generation` / `scene_epoch`（古い世代は `StaleGeneration` で拒否） | RustNT 側に無い |
| 入力イベント経路 | 無し | `DisplayEvent` 列挙に配送経路が無い | 未確認 |
| フォーカス・z 順 | 無し | `CommitScene` の `focus` / `selection`、`placement{z, visible}` | RustNT 側に無い |
| フィードバックの非同期性 | 同期的な `present` のみ | `FramePresented{commit_id, timestamp, refresh_ns, seq, flags}` 等の非同期 `DisplayEvent` | 同期／非同期の違い |

## 3. 提案（非拘束・Xwin 側承認待ち）

- `XwinAdapter` を「surface descriptor（`placement`, `z`, `visible`, `app_id`）+ pixel payload（`width`, `height`, `stride`, `format`）+ 世代」を受けるコマンド列（論理フレーム）へ拡張する。
- 実際の Unix socket JSON 送信は `no_std` 外（COSM PAL / ブリッジ側）に置く。
- HWND ↔ surface id 対応表は RustNT 側が保持する。

## 4. ADMIN / Xwin 判断事項

- surface id 採番規則
- `app_id` の決め方
- 入力イベント配送経路
- pixel format の合意（`XRGB8888`）
- Windows クライアントが Wayland クライアント（`waylandd` 経由）か専用経路か
- Unix socket が `no_std` / 隔離ドメインから使えるか

## 5. 未確認事項

- 入力イベントの配送経路: 未確認。
- 上記 4. の判断事項すべて: 未確認。
- 本調査では何も実装・断定していない。

## 6. 実装状況（更新）

- `rustnt/crates/xwin_bridge/src/wire.rs`（`#![no_std]` + `alloc`・外部依存ゼロ）:
  - 単一・複数ウィンドウ `CommitScene`（`encode_commit_scene_line` / `encode_commit_scene_multi_line`）、出力列挙・トポロジ取得（`encode_enumerate_outputs_line` / `encode_get_output_topology_line`）、ポインタ入力注入（`encode_inject_relative_pointer_motion_line`）、および `DisplayEvent` / `WaylandEvent` 最小パーサ（`parse_xwin_event_line`）を実装済み。
  - デフォルト規約: `surface_id = "rustnt-<hwnd>"`, `app_id = "rustnt.win32"`, `format = XRGB8888 (1)`。本番出力名は `EnumerateOutputs` / `GetOutputTopology` から動的に渡す（`eDP-1` 固定非前提）。
- `rustnt/crates/xwin_host_adapter/`（独立ホスト側クレート）:
  - `std::os::unix::net::UnixStream` による 1 行 1 JSON 送受信アダプタ（`UnixXwinTransport`）を `rustnt` 本体の `no_std` ワークスペース外に分離実装済み。
  - ローカル `UnixListener` ループバック E2E（出力列挙 → トポロジ → 複数ウィンドウ `CommitScene` → `SceneCommitted` → `FramePresented` → `RelativePointerMotion` → `WindowManager` 配送 → 破棄）PASS。
- 実 `TUFF-Xwin` (`waybroker-common::IpcEnvelope`) との双方向 `serde_json` 相互運用検証（7 項目）PASS。
- 残る工程: `TUFF-Xwin` 実デーモン（`displayd` / `waylandd` / `compd`）プロセス間での実画面表示・キーボード/マウス操作 E2E。
