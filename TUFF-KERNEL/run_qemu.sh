#!/bin/bash
set -euo pipefail

# TUFF-KERNEL PoCをビルドしてQEMUでテスト起動するスクリプト

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$DIR"
: > "$DIR/qemu_serial.log"
TARGET_DIR="${CARGO_TARGET_DIR:-$DIR/target}"
MEDIA_DIR="${QEMU_MEDIA_DIR:-$TARGET_DIR}"
SERIAL_FILE="${QEMU_SERIAL_FILE:-$DIR/qemu_serial.log}"

# 1. ビルド
STORAGE_PROBE=${STORAGE_PROBE:-0}
BUILD_FEATURES=()
if [[ "$STORAGE_PROBE" == "1" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-probe)
elif [[ "$STORAGE_PROBE" == "3" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-3n-probe)
elif [[ "$STORAGE_PROBE" == "verify" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-3n-verify-probe)
elif [[ "$STORAGE_PROBE" == "4096" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-3n-4096-probe)
elif [[ "$STORAGE_PROBE" == "4096-verify" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-3n-4096-verify-probe)
elif [[ "$STORAGE_PROBE" == "queue-4096" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-3n-queue-probe)
elif [[ "$STORAGE_PROBE" == "virtio-wrap" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-virtio-wrap-probe)
elif [[ "$STORAGE_PROBE" == "ssdg" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-ssdg-probe)
elif [[ "$STORAGE_PROBE" == "r07-frontier-witness" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r07-frontier-witness)
elif [[ "$STORAGE_PROBE" == "r07-parent-checkpoint" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r07-parent-checkpoint)
elif [[ "$STORAGE_PROBE" == "r07-advance-frontier" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r07-advance-frontier)
elif [[ "$STORAGE_PROBE" == "f01-pre-replica1" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r07-f01)
elif [[ "$STORAGE_PROBE" == "f02-one-replica" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r07-f02)
elif [[ "$STORAGE_PROBE" == "f03-before-allocation-ack" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r07-f03)
elif [[ "$STORAGE_PROBE" == "r07-recover-witness" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r07-recover-witness)
elif [[ "$STORAGE_PROBE" == "f03-recover" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r07-recover-f03)
elif [[ "$STORAGE_PROBE" == "r06-dual" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r06-dual)
elif [[ "$STORAGE_PROBE" == "r06-control" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r06-control)
elif [[ "$STORAGE_PROBE" == "p3-p5" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-p3-p5-integrated-probe)
elif [[ "$STORAGE_PROBE" == "p3-p5-recover" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-p3-p5-recover-probe)
elif [[ "$STORAGE_PROBE" == "p3-p5-reader" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-p3-p5-reader-probe)
elif [[ "$STORAGE_PROBE" == "p3-p5-sjn-human" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-p3-p5-sjn-human-probe)
elif [[ "$STORAGE_PROBE" == "p3-p5-sjn-human-branch-b" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-p3-p5-sjn-human-branch-b-probe)
elif [[ "$STORAGE_PROBE" == "p3-p5-human-commit" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-p3-p5-human-commit-probe)
elif [[ "$STORAGE_PROBE" == "p3-p5-human-reject" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-p3-p5-human-reject-probe)
fi
if [[ -n "${P3P5_FAULT_POINT:-}" ]]; then
    case "$P3P5_FAULT_POINT" in
        FMC_REPLICA3_VERIFIED_PRE_EVIDENCE) BUILD_FEATURES+=(--features p3p5-stop-fmc3) ;;
        EVIDENCE_REPLICA1_VERIFIED_PRE_REPLICA2) BUILD_FEATURES+=(--features p3p5-stop-evidence1) ;;
        EVIDENCE_REPLICA2_VERIFIED_PRE_REPLICA3) BUILD_FEATURES+=(--features p3p5-stop-evidence2) ;;
        EVIDENCE_REPLICA3_VERIFIED_PRE_CURRENT_SWAP) BUILD_FEATURES+=(--features p3p5-stop-evidence3) ;;
        P3_P5_H02_HUMAN_COMMIT_EVIDENCE3_VERIFIED_PRE_CURRENT_SWAP) BUILD_FEATURES+=(--features p3p5-stop-h02) ;;
        P3_P5_H03_HUMAN_REJECT_EVIDENCE2_VERIFIED_PRE_REPLICA3) BUILD_FEATURES+=(--features p3p5-stop-h03) ;;
        P3_P5_H04_HUMAN_REJECT_EVIDENCE3_VERIFIED_PRE_CURRENT_SWAP) BUILD_FEATURES+=(--features p3p5-stop-h04) ;;
        *) echo "Unknown P3P5_FAULT_POINT: $P3P5_FAULT_POINT" >&2; exit 2 ;;
    esac
fi
echo "Building TUFF-KERNEL..."
cargo build "${BUILD_FEATURES[@]}"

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

if [[ ! -f "$OVMF_VARS" ]]; then
    cp "$OVMF_VARS_TEMPLATE" "$OVMF_VARS"
fi

# QEMU KVMの有効化確認
QEMU_ACCEL=()
if [[ -e /dev/kvm && -r /dev/kvm && -w /dev/kvm ]]; then
    QEMU_ACCEL=(-enable-kvm -cpu host)
fi

echo "Starting QEMU..."
: > "$SERIAL_FILE"
QEMU_STORAGE=()
if [[ "$STORAGE_PROBE" == "1" ]]; then
    STORAGE_IMAGE="$MEDIA_DIR/storage-qemu-probe.raw"
    if [[ ! -f "$STORAGE_IMAGE" ]]; then
        truncate -s 64M "$STORAGE_IMAGE"
    fi
    QEMU_STORAGE=(-drive "id=storageprobe,if=none,format=raw,file=$STORAGE_IMAGE" -device virtio-blk-pci,drive=storageprobe,disable-legacy=off)
elif [[ "$STORAGE_PROBE" == "3" ]]; then
    for index in 0 1 2; do
        image="$MEDIA_DIR/storage-qemu-3n-${index}.raw"
        if [[ ! -f "$image" ]]; then
            truncate -s 64M "$image"
        fi
        QEMU_STORAGE+=(-drive "id=storageprobe${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storageprobe${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "r06-same-3n" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r06-same-3n)
    for index in 0 1 2 3; do
        image="$MEDIA_DIR/storage-qemu-r06-${index}.raw"
        [[ -f "$image" ]] || { echo "Missing R06 same-3N media: $image" >&2; exit 1; }
        QEMU_STORAGE+=(-drive "id=storager06s${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storager06s${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "r06-control" ]]; then
    BUILD_FEATURES+=(--features storage-qemu-r06-control)
    for index in 0 1 2 3; do
        image="$MEDIA_DIR/storage-qemu-r07-${index}.raw"
        [[ -f "$image" ]] || { echo "Missing R06 control media: $image" >&2; exit 1; }
        QEMU_STORAGE+=(-drive "id=storager06c${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storager06c${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "r07-frontier-witness" || "$STORAGE_PROBE" == "r07-parent-checkpoint" || "$STORAGE_PROBE" == "r07-advance-frontier" || "$STORAGE_PROBE" == "f01-pre-replica1" || "$STORAGE_PROBE" == "f02-one-replica" || "$STORAGE_PROBE" == "f03-before-allocation-ack" || "$STORAGE_PROBE" == "r07-recover-witness" || "$STORAGE_PROBE" == "f03-recover" ]]; then
    for index in 0 1 2 3; do
        image="$MEDIA_DIR/storage-qemu-r07-${index}.raw"
        if [[ ("$STORAGE_PROBE" == "r07-recover-witness" || "$STORAGE_PROBE" == "f03-recover") && ! -f "$image" ]]; then
            echo "Missing R07 media: $image" >&2
            exit 1
        fi
        [[ -f "$image" ]] || truncate -s 64M "$image"
        QEMU_STORAGE+=(-drive "id=storager07${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storager07${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "r06-dual" ]]; then
    for index in 0 1 2 3 4 5 6; do
        image="$MEDIA_DIR/storage-qemu-r06-${index}.raw"
        [[ -f "$image" ]] || { echo "Missing R06 media: $image" >&2; exit 1; }
        QEMU_STORAGE+=(-drive "id=storager06${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storager06${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "ssdg" ]]; then
    for index in 0 1 2; do
        image="$MEDIA_DIR/storage-qemu-ssdg-${index}.raw"
        [[ -f "$image" ]] || truncate -s 64M "$image"
        QEMU_STORAGE+=(-drive "id=storagessdg${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storagessdg${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "p3-p5" || "$STORAGE_PROBE" == "p3-p5-recover" || "$STORAGE_PROBE" == "p3-p5-reader" ]]; then
    media_prefix="storage-qemu-p3-p5"
    [[ "${SSDG_RECOVERY:-0}" == "1" ]] && media_prefix="storage-qemu-ssdg"
    for index in 0 1 2; do
        image="$MEDIA_DIR/${media_prefix}-${index}.raw"
        if [[ ! -f "$image" && ( "$STORAGE_PROBE" == "p3-p5-recover" || "$STORAGE_PROBE" == "p3-p5-reader" ) ]]; then
            echo "Missing P3-P5 recovery image: $image" >&2
            exit 1
        fi
        [[ -f "$image" ]] || truncate -s 64M "$image"
        QEMU_STORAGE+=(-drive "id=storagep3p5${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storagep3p5${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "p3-p5-sjn-human" || "$STORAGE_PROBE" == "p3-p5-sjn-human-branch-b" || "$STORAGE_PROBE" == "p3-p5-human-reject" ]]; then
    for index in 0 1 2; do
        image="$MEDIA_DIR/storage-qemu-p3-p5-${index}.raw"
        [[ -f "$image" ]] || truncate -s 64M "$image"
        QEMU_STORAGE+=(-drive "id=storagesjn${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storagesjn${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "p3-p5-human-commit" ]]; then
    for index in 0 1 2; do
        image="$MEDIA_DIR/storage-qemu-p3-p5-${index}.raw"
        [[ -f "$image" ]] || truncate -s 64M "$image"
        QEMU_STORAGE+=(-drive "id=storagecommit${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storagecommit${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "verify" ]]; then
    for index in 0 1 2; do
        image="$MEDIA_DIR/storage-qemu-3n-${index}.raw"
        if [[ ! -f "$image" ]]; then
            echo "Missing restart-verify image: $image" >&2
            exit 1
        fi
        if [[ "${STORAGE_VERIFY_MISSING_INDEX:-}" == "$index" ]]; then
            continue
        fi
        QEMU_STORAGE+=(-drive "id=storageverify${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storageverify${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "queue-4096" ]]; then
    for index in 0 1 2; do
        image="$MEDIA_DIR/storage-qemu-3n-queue-${index}.raw"
        [[ -f "$image" ]] || truncate -s 64M "$image"
        if [[ "${STORAGE_VERIFY_MISSING_INDEX:-}" == "$index" ]]; then
            continue
        fi
        QEMU_STORAGE+=(-drive "id=storagequeue${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storagequeue${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "virtio-wrap" ]]; then
    for index in 0 1 2; do
        image="$MEDIA_DIR/storage-virtio-wrap-${index}.raw"
        if [[ ! -f "$image" ]]; then
            truncate -s 512M "$image"
        fi
        QEMU_STORAGE+=(-drive "id=storagewrap${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storagewrap${index},disable-legacy=off")
    done
elif [[ "$STORAGE_PROBE" == "4096" || "$STORAGE_PROBE" == "4096-verify" ]]; then
    for index in 0 1 2; do
        image="$MEDIA_DIR/storage-qemu-3n-4096-${index}.raw"
        if [[ ! -f "$image" ]]; then
            if [[ "$STORAGE_PROBE" == "4096-verify" ]]; then
                echo "Missing 4096 restart-verify image: $image" >&2
                exit 1
            fi
            truncate -s 64M "$image"
        fi
        if [[ "${STORAGE_VERIFY_MISSING_INDEX:-}" == "$index" ]]; then
            continue
        fi
        QEMU_STORAGE+=(-drive "id=storage4096${index},if=none,format=raw,file=$image" -device "virtio-blk-pci,drive=storage4096${index},disable-legacy=off")
    done
fi
setsid qemu-system-x86_64 \
    "${QEMU_ACCEL[@]}" \
    -machine q35 \
    -m 512M \
    -vga std \
    -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE" \
    -drive if=pflash,format=raw,file="$OVMF_VARS" \
    -drive format=raw,file=fat:rw:"$ESP_DIR" \
    "${QEMU_STORAGE[@]}" \
    -net none \
    -nographic \
    -serial file:"$SERIAL_FILE" &

QEMU_PID=$!
QEMU_PGID="-$QEMU_PID"
if [[ -n "${QEMU_EXTERNAL_PID_FILE:-}" ]]; then
    printf '%s\n' "$QEMU_PID" > "$QEMU_EXTERNAL_PID_FILE"
    if wait "$QEMU_PID"; then
        qemu_status=0
    else
        qemu_status=$?
    fi
    if [[ -n "${QEMU_EXTERNAL_STATUS_FILE:-}" ]]; then
        printf '%s\n' "$qemu_status" > "$QEMU_EXTERNAL_STATUS_FILE"
    fi
    exit 0
fi
if [[ -n "${QEMU_STOP_ON_SERIAL:-}" ]]; then
    deadline=$((SECONDS + ${QEMU_STOP_TIMEOUT_SECONDS:-30}))
    while kill -0 "$QEMU_PID" 2>/dev/null && (( SECONDS < deadline )); do
        if [[ -f "$SERIAL_FILE" ]] && rg -q -- "$QEMU_STOP_ON_SERIAL" "$SERIAL_FILE"; then
            echo "Stopping QEMU after serial marker: $QEMU_STOP_ON_SERIAL"
            kill -KILL -- "$QEMU_PGID" 2>/dev/null || kill -KILL "$QEMU_PID" 2>/dev/null || true
            break
        fi
        sleep 0.1
    done
else
    sleep "${QEMU_RUNTIME_SECONDS:-15}"
fi
kill "$QEMU_PID" 2>/dev/null || true
wait "$QEMU_PID" 2>/dev/null || true
echo "QEMU run finished. Serial output captured in $SERIAL_FILE."
