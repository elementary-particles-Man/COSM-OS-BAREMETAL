#!/bin/bash
set -euo pipefail

echo "Checking TUFF-KERNEL Rust build environment..."

check_fail=0

if ! command -v rustc >/dev/null 2>&1; then
    echo "[MISSING] rustc"
    check_fail=1
else
    echo "[OK] rustc: $(rustc --version)"
fi

if ! command -v cargo >/dev/null 2>&1; then
    echo "[MISSING] cargo"
    check_fail=1
else
    echo "[OK] cargo: $(cargo --version)"
fi

sysroot="$(rustc --print sysroot 2>/dev/null || true)"
rust_src="$sysroot/lib/rustlib/src/rust/library"

if [ -d "$rust_src" ]; then
    echo "[OK] rust-src present: $rust_src"
else
    echo "[BLOCKED] rust-src missing: $rust_src"
    echo "          build-std for x86_64-unknown-none cannot complete without it."
    check_fail=1
fi

if [ "$check_fail" -eq 0 ]; then
    echo "TUFF-KERNEL build environment is ready for cargo check/build."
else
    echo "TUFF-KERNEL build environment is not ready; no downloads were attempted."
fi

exit "$check_fail"
