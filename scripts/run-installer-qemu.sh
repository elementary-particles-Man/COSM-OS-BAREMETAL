#!/bin/bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST_DIR="$REPO_ROOT/dist/latest"
INSTALLER_IMAGE="$DIST_DIR/images/tuff-os-installer.img"
TARGET_IMAGE="$DIST_DIR/images/tuff-os-target.img"
TIMEOUT_SECONDS=15
TAIL_LINES=40
BUILD_FIRST=0
TARGET_SIZE_MB=64

while [[ $# -gt 0 ]]; do
    case "$1" in
        --timeout)
            TIMEOUT_SECONDS="${2:?missing value for --timeout}"
            shift 2
            ;;
        --tail)
            TAIL_LINES="${2:?missing value for --tail}"
            shift 2
            ;;
        --build)
            BUILD_FIRST=1
            shift
            ;;
        --target-size-mb)
            TARGET_SIZE_MB="${2:?missing value for --target-size-mb}"
            shift 2
            ;;
        *)
            echo "Unknown argument: $1"
            echo "Usage: $0 [--build] [--timeout SECONDS] [--tail LINES] [--target-size-mb N]"
            exit 1
            ;;
    esac
done

require_cmd() {
    if ! command -v "$1" >/dev/null 2>&1; then
        echo "Missing required command: $1"
        exit 1
    fi
}

for cmd in qemu-system-x86_64 timeout; do
    require_cmd "$cmd"
done

if [[ "$BUILD_FIRST" -eq 1 || ! -f "$INSTALLER_IMAGE" ]]; then
    "$REPO_ROOT/scripts/build-latest.sh"
fi

if [[ ! -f "$TARGET_IMAGE" ]]; then
    truncate -s "${TARGET_SIZE_MB}M" "$TARGET_IMAGE"
fi

OVMF_CODE="/usr/share/OVMF/OVMF_CODE_4M.fd"
OVMF_VARS_TEMPLATE="/usr/share/OVMF/OVMF_VARS_4M.fd"
OVMF_VARS="$DIST_DIR/qemu/OVMF_VARS_4M.fd"
SERIAL_LOG="$DIST_DIR/qemu/qemu_serial.log"

if [[ ! -f "$OVMF_CODE" || ! -f "$OVMF_VARS_TEMPLATE" ]]; then
    echo "OVMF firmware not found. Please install OVMF."
    exit 1
fi

mkdir -p "$DIST_DIR/qemu"
cp "$OVMF_VARS_TEMPLATE" "$OVMF_VARS"
: > "$SERIAL_LOG"

QEMU_ACCEL=()
if [[ -e /dev/kvm && -r /dev/kvm && -w /dev/kvm ]]; then
    QEMU_ACCEL=(-enable-kvm -cpu host)
fi

echo "Booting installer image for ${TIMEOUT_SECONDS}s..."
set +e
timeout --foreground "${TIMEOUT_SECONDS}s" qemu-system-x86_64 \
    "${QEMU_ACCEL[@]}" \
    -machine q35 \
    -m 512M \
    -vga std \
    -monitor none \
    -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE" \
    -drive if=pflash,format=raw,file="$OVMF_VARS" \
    -drive format=raw,file="$INSTALLER_IMAGE" \
    -drive if=none,id=target0,format=raw,file="$TARGET_IMAGE" \
    -device virtio-blk-pci,drive=target0 \
    -net none \
    -nographic \
    -serial file:"$SERIAL_LOG"
QEMU_STATUS=$?
set -e

if [[ "$QEMU_STATUS" -ne 0 && "$QEMU_STATUS" -ne 124 ]]; then
    echo "QEMU exited with status $QEMU_STATUS"
    exit "$QEMU_STATUS"
fi

echo "QEMU run finished. Serial output captured in $SERIAL_LOG"
echo
echo "Last ${TAIL_LINES} lines of serial log:"
tail -n "$TAIL_LINES" "$SERIAL_LOG"
