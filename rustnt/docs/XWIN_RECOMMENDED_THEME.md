# Xwin 推奨ルック＆フィール（非必須・既定候補）

## 方針
- GUI の契約正本・表示境界は **100% Xwin**（`displayd` / `waylandd` / `compd`）とする。
- Windows 互換のルック＆フィール再現は **システム必須要件ではない**。
- ユーザーから特別な指定がない場合の推奨 X-window テーマ候補を以下に記録する。

## 既定推奨候補
- **`B00merang-Project/Windows-10`（ライトテーマを既定）**（任意ダーク版: `B00merang-Project/Windows-10-Dark`）
  - 対象基盤: XFCE / GTK / `xfwm4`（X11）
  - 位置づけ: Windows ユーザー向けの既定ライトテーマ候補（任意導入・非必須）。QEMU の GUI 確認テスト環境でもこれを基準とし、より軽量・高速な OSS 代替があれば差し替え可。

## その他候補（用途別）
- **Windows 7 Aero 風**: `AeroThemePlasma`（KDE Plasma / Wayland）
- **Windows 10 / 11 風（多機能）**: `Jeysef/KDE-Windows-Modern`、`Kalaminator/Win12`、`yeyushengfan258/Win11OS-kde`（KDE Plasma）
- **軽量 X11 / クラシック**: `Chicago95`（Win95 / XFCE）、`IceWM`（`salihgerdan/icewm-windowsnt-theme`, `dibof228/winbasic`）、`FVWM`（`Redmond98` / `RedmondXP`）

## ライセンス・クリーンルーム境界
- Microsoft 由来のプロプライエタリ資産（Segoe UI / Tahoma 等のフォント、システム効果音、公式アイコン・壁紙等）は一切取り込まない。
- 導入・参照する場合はテーマ定義等の OSS 部分に限定し、フォント・アイコン・音声は OSS 代替または自前資産を使用する。
