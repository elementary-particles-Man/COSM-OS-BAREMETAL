#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
KERNEL_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
REPO_ROOT="$(cd "${KERNEL_DIR}/../.." && pwd)"
TARGET="${TARGET:-x86_64-unknown-none}"
PROFILE="${BUILD_PROFILE:-debug}"
OUT_DIR="${KERNEL_OUT_DIR:-${REPO_ROOT}/BOOT-TUFF/out}"

case "${PROFILE}" in
  debug|release) ;;
  *)
    echo "[ERROR] BUILD_PROFILE must be debug or release: ${PROFILE}" >&2
    exit 2
    ;;
esac

echo "[INFO] Repo root: ${REPO_ROOT}"
echo "[INFO] Kernel dir: ${KERNEL_DIR}"
echo "[INFO] Target: ${TARGET}"
echo "[INFO] Profile: ${PROFILE}"

cd "${KERNEL_DIR}"

if [ -x "scripts/check-build-env.sh" ]; then
  echo "[INFO] Running kernel build environment check..."
  scripts/check-build-env.sh
fi

if command -v rustup >/dev/null 2>&1; then
  if ! rustup target list --installed | grep -qx "${TARGET}"; then
    echo "[INFO] Installing Rust target: ${TARGET}"
    rustup target add "${TARGET}"
  fi

  if ! rustup component list --installed | grep -q '^rust-src'; then
    echo "[INFO] Installing rust-src component"
    rustup component add rust-src
  fi
else
  echo "[WARN] rustup not found. Assuming target/toolchain are already available."
fi

CARGO_TARGET_ROOT="${CARGO_TARGET_DIR:-${KERNEL_DIR}/target}"

if [ "${PROFILE}" = "release" ]; then
  cargo build --target "${TARGET}" --bin tuff-baremetal --features elf-entry --release
  BUILT_ELF="${CARGO_TARGET_ROOT}/${TARGET}/release/tuff-baremetal"
else
  cargo build --target "${TARGET}" --bin tuff-baremetal --features elf-entry
  BUILT_ELF="${CARGO_TARGET_ROOT}/${TARGET}/debug/tuff-baremetal"
fi

if [ ! -f "${BUILT_ELF}" ]; then
  echo "[ERROR] Kernel artifact not found: ${BUILT_ELF}" >&2
  exit 1
fi

mkdir -p "${OUT_DIR}"
cp "${BUILT_ELF}" "${OUT_DIR}/TUFF-BAREMETAL-rust.elf"

if command -v sha256sum >/dev/null 2>&1; then
  sha256sum "${OUT_DIR}/TUFF-BAREMETAL-rust.elf"
elif command -v shasum >/dev/null 2>&1; then
  shasum -a 256 "${OUT_DIR}/TUFF-BAREMETAL-rust.elf"
fi

echo "[OK] Built TUFF BAREMETAL kernel: ${OUT_DIR}/TUFF-BAREMETAL-rust.elf"
