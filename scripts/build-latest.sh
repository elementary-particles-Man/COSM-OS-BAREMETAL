#!/bin/bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
KERNEL_DIR="$REPO_ROOT/TUFF-KERNEL"
DIST_DIR="$REPO_ROOT/dist/latest"
PROFILE="release"
IMAGE_SIZE_MB=64
ESP_SIZE_MB=32

while [[ $# -gt 0 ]]; do
    case "$1" in
        --profile)
            PROFILE="${2:?missing value for --profile}"
            shift 2
            ;;
        --image-size-mb)
            IMAGE_SIZE_MB="${2:?missing value for --image-size-mb}"
            shift 2
            ;;
        --esp-size-mb)
            ESP_SIZE_MB="${2:?missing value for --esp-size-mb}"
            shift 2
            ;;
        *)
            echo "Unknown argument: $1"
            echo "Usage: $0 [--profile debug|release] [--image-size-mb N] [--esp-size-mb N]"
            exit 1
            ;;
    esac
done

if [[ "$PROFILE" != "debug" && "$PROFILE" != "release" ]]; then
    echo "Unsupported profile: $PROFILE"
    exit 1
fi

if (( ESP_SIZE_MB >= IMAGE_SIZE_MB )); then
    echo "ESP size must be smaller than image size."
    exit 1
fi

require_cmd() {
    if ! command -v "$1" >/dev/null 2>&1; then
        echo "Missing required command: $1"
        exit 1
    fi
}

for cmd in cargo sgdisk mformat mmd mcopy mdir; do
    require_cmd "$cmd"
done

BUILD_ARGS=(build)
if [[ "$PROFILE" == "release" ]]; then
    BUILD_ARGS+=(--release)
fi

echo "Building TUFF-KERNEL ($PROFILE)..."
(
    cd "$KERNEL_DIR"
    cargo "${BUILD_ARGS[@]}"
)

TARGET_DIR="${CARGO_TARGET_DIR:-$KERNEL_DIR/target}"
EFI_SOURCE="$TARGET_DIR/x86_64-unknown-uefi/$PROFILE/tuff-kernel.efi"
if [[ ! -f "$EFI_SOURCE" ]]; then
    echo "Expected EFI binary not found: $EFI_SOURCE"
    exit 1
fi

rm -rf "$DIST_DIR"
mkdir -p "$DIST_DIR/uefi/EFI/BOOT" "$DIST_DIR/images"

cp "$EFI_SOURCE" "$DIST_DIR/uefi/tuff-kernel.efi"
cp "$EFI_SOURCE" "$DIST_DIR/uefi/EFI/BOOT/BOOTX64.EFI"

INSTALLER_IMAGE="$DIST_DIR/images/tuff-os-installer.img"
TARGET_IMAGE="$DIST_DIR/images/tuff-os-target.img"

truncate -s "${IMAGE_SIZE_MB}M" "$INSTALLER_IMAGE"
truncate -s "${IMAGE_SIZE_MB}M" "$TARGET_IMAGE"

sgdisk --zap-all "$INSTALLER_IMAGE" >/dev/null
sgdisk --zap-all "$TARGET_IMAGE" >/dev/null

PART_START_SECTOR=2048
SECTOR_SIZE=512
PART_SECTORS=$((ESP_SIZE_MB * 1024 * 1024 / SECTOR_SIZE))
PART_END_SECTOR=$((PART_START_SECTOR + PART_SECTORS - 1))
PART_OFFSET=$((PART_START_SECTOR * SECTOR_SIZE))

sgdisk -og "$INSTALLER_IMAGE" >/dev/null
sgdisk -n 1:${PART_START_SECTOR}:${PART_END_SECTOR} -t 1:ef00 -c 1:TUFF-ESP "$INSTALLER_IMAGE" >/dev/null

mformat -i "${INSTALLER_IMAGE}@@${PART_OFFSET}" -F -v TUFF_ESP ::
mmd -i "${INSTALLER_IMAGE}@@${PART_OFFSET}" ::/EFI
mmd -i "${INSTALLER_IMAGE}@@${PART_OFFSET}" ::/EFI/BOOT
mcopy -i "${INSTALLER_IMAGE}@@${PART_OFFSET}" "$DIST_DIR/uefi/EFI/BOOT/BOOTX64.EFI" ::/EFI/BOOT/BOOTX64.EFI

mkdir -p "$DIST_DIR/qemu"

cat > "$DIST_DIR/manifest.txt" <<EOF
profile=$PROFILE
installer_efi=$DIST_DIR/uefi/EFI/BOOT/BOOTX64.EFI
installer_image=$INSTALLER_IMAGE
target_image=$TARGET_IMAGE
image_size_mb=$IMAGE_SIZE_MB
esp_size_mb=$ESP_SIZE_MB
EOF

echo "Latest artifacts replaced in $DIST_DIR"
echo "Installer image: $INSTALLER_IMAGE"
echo "Target image:    $TARGET_IMAGE"
echo "Staged UEFI tree:"
mdir -i "${INSTALLER_IMAGE}@@${PART_OFFSET}" ::/EFI/BOOT
