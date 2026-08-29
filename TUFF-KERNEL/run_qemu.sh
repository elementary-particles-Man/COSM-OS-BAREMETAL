#!/bin/bash
set -euo pipefail

# TUFF-KERNEL PoCをビルドしてQEMUでテスト起動するスクリプト

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$DIR"
QEMU_MEMORY="${QEMU_MEMORY:-512M}"
QEMU_TIMEOUT="${QEMU_TIMEOUT:-15}"
QEMU_SERIAL_LOG="${QEMU_SERIAL_LOG:-$DIR/qemu_serial_${QEMU_MEMORY}.log}"
TARGET_DIR="${CARGO_TARGET_DIR:-$DIR/target}"

# 1. ビルド
echo "Building TUFF-KERNEL..."
CARGO_TARGET_DIR="$TARGET_DIR" cargo build

# 2. ESPディレクトリの準備
ESP_DIR="$TARGET_DIR/esp"
mkdir -p "$ESP_DIR/EFI/BOOT"
cp "$TARGET_DIR/x86_64-unknown-uefi/debug/tuff-kernel.efi" "$ESP_DIR/EFI/BOOT/BOOTX64.EFI"

# 3. OVMFファームウェアの設定
OVMF_CODE="/usr/share/OVMF/OVMF_CODE_4M.fd"
OVMF_VARS_TEMPLATE="/usr/share/OVMF/OVMF_VARS_4M.fd"
OVMF_VARS="$TARGET_DIR/OVMF_VARS_4M.fd"

if [[ ! -f "$OVMF_CODE" ]]; then
    echo "OVMF firmware not found. Please install OVMF (e.g., sudo apt install ovmf)"
    exit 1
fi

rm -f "$QEMU_SERIAL_LOG"
cp "$OVMF_VARS_TEMPLATE" "$OVMF_VARS"

# QEMU KVMの有効化確認
QEMU_ACCEL=()
if [[ -e /dev/kvm && -r /dev/kvm && -w /dev/kvm ]]; then
    QEMU_ACCEL=(-enable-kvm -cpu host)
fi

echo "Starting QEMU..."
qemu-system-x86_64 \
    "${QEMU_ACCEL[@]}" \
    -machine q35 \
    -m "$QEMU_MEMORY" \
    -vga std \
    -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE" \
    -drive if=pflash,format=raw,file="$OVMF_VARS" \
    -drive format=raw,file=fat:rw:"$ESP_DIR" \
    -net none \
    -nographic \
    -serial file:"$QEMU_SERIAL_LOG" &

QEMU_PID=$!
sleep "$QEMU_TIMEOUT"
if kill -0 "$QEMU_PID" 2>/dev/null; then
    kill "$QEMU_PID" || true
    wait "$QEMU_PID" 2>/dev/null || true
else
    wait "$QEMU_PID"
fi
test -s "$QEMU_SERIAL_LOG"
echo "QEMU run finished. Serial output captured in $QEMU_SERIAL_LOG."
