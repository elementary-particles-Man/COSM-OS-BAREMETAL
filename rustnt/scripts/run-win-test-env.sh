#!/usr/bin/env bash
set -euo pipefail

RUSTNT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

echo "=== [1/3] RustNT workspace & E2E verification (17 crates, no_std) ==="
cargo test --manifest-path "${RUSTNT_DIR}/Cargo.toml" --workspace --quiet

echo "=== [2/3] 64-bit Long Mode WinPE/PE32+ QEMU runner (8 modes) ==="
bash "${RUSTNT_DIR}/pe_runner/run_tests.sh"

echo "=== [3/3] Real UEFI (OVMF) -> Win PE32+ runner (4 modes) ==="
bash "${RUSTNT_DIR}/uefi_runner/run_uefi_tests.sh"

echo "=== Summary ==="
echo "PASS: RustNT workspace + Multiboot 64-bit + real UEFI (OVMF) Win test environment ready."
echo "GUI boundary: 100% Xwin (default optional light theme: B00merang-Project/Windows-10)."
