#!/bin/bash
set -e

# TUFF-OS-BAREMETAL Baseline Hygiene Script
# This script ensures the kernel follows the basic quality standards.

echo "TUFF-OS-BAREMETAL: Starting hygiene check..."

# Determine script directory
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

cd "$REPO_ROOT/TUFF-KERNEL"

# Ensure cargo/rustup is in PATH
export PATH="/root/.cargo/bin:$PATH"

# Detect cargo
CARGO=$(which cargo 2>/dev/null || echo "cargo")

echo "Checking code format..."
$CARGO +nightly fmt --check

echo "Checking compilation..."
$CARGO +nightly check

echo "TUFF-OS-BAREMETAL: Hygiene check passed."
