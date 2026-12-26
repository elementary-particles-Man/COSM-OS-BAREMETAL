#!/usr/bin/env bash
set -euo pipefail

RUSTNT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

echo "=== [1/2] RustNT workspace & E2E verification (17 crates, no_std) ==="
cargo test --manifest-path "${RUSTNT_DIR}/Cargo.toml" --workspace --quiet

echo "=== [2/2] 64-bit Long Mode WinPE/PE32+ QEMU runner (8 modes) ==="
bash "${RUSTNT_DIR}/pe_runner/run_tests.sh"

echo "=== Summary ==="
echo "PASS: RustNT workspace + 64-bit PE32+ QEMU test environment ready."
echo "GUI boundary: 100% Xwin (default optional light theme: B00merang-Project/Windows-10)."
