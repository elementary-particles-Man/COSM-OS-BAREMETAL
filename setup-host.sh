#!/bin/bash
set -euo pipefail

DRY_RUN=0

if [[ "${1:-}" == "--dry-run" ]]; then
    DRY_RUN=1
fi

if ! command -v apt-get >/dev/null 2>&1; then
    echo "This setup script currently supports Debian/Ubuntu hosts with apt-get."
    exit 1
fi

APT_PACKAGES=(
    build-essential
    pkg-config
    make
    cmake
    git
    curl
    wget
    unzip
    zip
    gdb
    qemu-system-x86
    ovmf
    mtools
    dosfstools
    gdisk
    parted
    xorriso
    grub-pc-bin
    grub-efi-amd64-bin
    clang
    lld
    llvm
    nasm
    python3
    python3-pip
    ripgrep
)

run_cmd() {
    if [[ "$DRY_RUN" -eq 1 ]]; then
        printf '[dry-run] '
        printf '%q ' "$@"
        printf '\n'
    else
        "$@"
    fi
}

if [[ "$EUID" -eq 0 ]]; then
    SUDO=()
else
    SUDO=(sudo)
fi

echo "Installing Debian host packages..."
run_cmd "${SUDO[@]}" apt-get update
run_cmd "${SUDO[@]}" apt-get install -y "${APT_PACKAGES[@]}"

if ! command -v rustup >/dev/null 2>&1; then
    echo "Installing rustup..."
    if [[ "$DRY_RUN" -eq 1 ]]; then
        echo "[dry-run] curl https://sh.rustup.rs | sh -s -- -y"
    else
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
    fi
fi

export PATH="$HOME/.cargo/bin:$PATH"

echo "Installing Rust nightly toolchain and components..."
run_cmd rustup toolchain install nightly
run_cmd rustup component add \
    rust-src \
    rustfmt \
    clippy \
    rust-analyzer \
    llvm-tools-preview \
    --toolchain nightly-x86_64-unknown-linux-gnu
run_cmd rustup target add x86_64-unknown-uefi --toolchain nightly-x86_64-unknown-linux-gnu

echo "Host setup complete."
