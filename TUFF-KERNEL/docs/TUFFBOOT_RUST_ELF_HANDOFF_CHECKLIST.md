# TUFFboot -> Rust ELF Handoff Checklist

本ドキュメントは、`TUFFboot.efi` (UEFI) から `TUFF-BAREMETAL-rust.elf` (Rust 形式カーネル) への移行およびハンドオフ仕様を定義する。
現在は `rust-src` 欠落によりビルドが不可であるため、設計の固定と事前チェックリストの作成に留める。

## Handoff Contract (ハンドオフ規定)

### 1. Artifact Definition
- **Rust Kernel Artifact**: `TUFF-BAREMETAL-rust.elf`
    - フォーマット: ELF64 (x86_64)
    - 配置場所: `\TUFF-OS\kernel\TUFF-BAREMETAL-rust.elf`
- **Compatibility Artifact**: `TUFF-BAREMETAL` (Linux-form / bzImage alias)
    - 既存の Linux 互換ハンドオフ用のバイナリ。Rust カーネルが準備できるまでのフォールバックとして維持する。

### 2. TUFFboot Lookup Priority
1. `\TUFF-OS\kernel\TUFF-BAREMETAL-rust.elf` (Rust Native ELF)
2. `\TUFF-OS\kernel\TUFF-BAREMETAL` (Linux-form Compatibility)
3. `\TUFF-OS\kernel\bzImage` (Legacy alias)

### 3. ELF Loading Preconditions
- **Memory Allocation**: ELF セクションの `p_paddr` または `p_vaddr` に基づき、UEFI メモリマップから利用可能な領域を確保してロードする。
- **Entry Point**: ELF ヘッダの `e_entry` を取得し、制御を移す。

### 4. BootInfo ABI (repr(C))
ハンドオフ時に `BootInfo` 構造体へのポインタを `rdi` レジスタ (x64 ABI 第一引数) に格納してカーネルを呼び出す。

```rust
#[repr(C)]
pub struct BootInfo {
    pub memory_map_addr: u64,
    pub memory_map_size: u64,
    pub framebuffer_addr: u64,
    pub framebuffer_size: u64,
    pub kernel_cmdline_addr: u64,
}
```

### 5. Resource Ownership
- **Memory Map**: UEFI 側で `ExitBootServices` を呼ぶ直前に取得した最新のメモリマップ情報を渡す。カーネルはこれを受け取り、自身の `FrameAllocator` を初期化する。
- **Framebuffer**: UEFI の `GraphicsOutputProtocol` で設定済みのリニアフレームバッファのアドレスを渡す。カーネルは初期ログ出力にこれを使用する。
- **Command Line**: UEFI 側で構築したコマンドライン文字列（UTF-8 または ASCII）を渡す。

### 6. Failure & Fallback Behavior
- `TUFF-BAREMETAL-rust.elf` の解析またはロードに失敗した場合は、直ちに `Compatibility Artifact` のロードを試みる。
- 全てのアーティファクトが見つからない、またはロードに失敗した場合は、UEFI 画面にエラーを表示して停止する。

---

## 実装前チェックリスト (Checklist)

### Build environment requirements
- [ ] `rust-src` が `/usr/lib/rustlib/src/rust/library` に存在する
- [ ] `cargo build-std` が `x86_64-unknown-none` ターゲットで成功する

### Rust kernel artifact requirements
- [ ] ELF64 形式であり、デバッグ情報が適切にストリップされている（またはサイズが許容範囲内）
- [ ] `_start` シンボルがエントリーポイントとして正しく設定されている
- [ ] すべてのセクションが UEFI のメモリ制限内に配置されている

### Linker script requirements
- [ ] カーネルのベースアドレスが 1MB (0x100000) 以降に配置されている
- [ ] メモリセクションの整列 (Alignment) が適切（4KB推奨）

### ELF loader requirements (TUFFboot)
- [ ] ELF ヘッダの妥当性確認（Magic number, Class, Machine）
- [ ] プログラムヘッダの解析とメモリへの展開
- [ ] `ExitBootServices` の呼び出しタイミングが ELF ロード後、エントリー呼び出し直前であること

### BootInfo ABI requirements
- [ ] `BootInfo` の構造が UEFI 側とカーネル側で完全に一致している
- [ ] `rdi` レジスタへのポインタ受け渡しが正しく行われている

### Memory map requirements
- [ ] UEFI memory map の各エントリがカーネル側でパース可能な形式である
- [ ] ロード領域と memory map 内の予約領域が衝突していない

### Framebuffer requirements
- [ ] 解像度とピクセル形式（BGR/RGB）の情報が正しく渡されているか（BootInfo 拡張検討）
- [ ] フレームバッファへの書き込みが保護例外を起こさない

### Serial log requirements
- [ ] COM1 (0x3f8) の初期化が UEFI とカーネルで重複して競合しないか

### Panic/failure behavior
- [ ] カーネル内でパニックが発生した際、シリアルポートにエラーを出力して `hlt` する

### Fallback behavior
- [ ] ELF ロード失敗時にシームレスに `boot_linux.rs` のフローへ戻れるか

---

## 境界条件 (Do-not-touch boundaries)
- **RADICAL / KAIRO**: 本ハンドオフ設計は TUFF-OS BAREMETAL 専用であり、RADICAL/KAIRO 側のブートフローには影響を与えない。
- **UEFI Implementation**: 今回は設計のみであり、`UEFI/src/boot_linux.rs` 等のコード変更は行わない。
