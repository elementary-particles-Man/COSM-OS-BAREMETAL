#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OVMF_CODE="/usr/share/OVMF/OVMF_CODE_4M.fd"
OVMF_VARS_SRC="/usr/share/OVMF/OVMF_VARS_4M.fd"
EFI_BIN="${SCRIPT_DIR}/target/x86_64-unknown-uefi/release/uefi_runner.efi"

if [[ ! -f "${OVMF_CODE}" || ! -f "${OVMF_VARS_SRC}" ]]; then
  echo "ERROR: OVMF firmware not found under /usr/share/OVMF/" >&2
  exit 1
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT
ESP="${TMP_DIR}/esp"
VARS="${TMP_DIR}/OVMF_VARS.fd"
SER="${TMP_DIR}/serial.txt"
mkdir -p "${ESP}/EFI/BOOT"

MODES=(
  "tls_cb:41"
  "reloc:43"
  "iat:45"
  "win_con:47"
  "gop_gui:49"
)

for entry in "${MODES[@]}"; do
  name="${entry%%:*}"
  expect="${entry##*:}"
  UEFI_RUNNER_MODE="${name}" cargo +nightly build --release \
    --manifest-path "${SCRIPT_DIR}/Cargo.toml" \
    --target x86_64-unknown-uefi --quiet
  cp "${EFI_BIN}" "${ESP}/EFI/BOOT/BOOTX64.EFI"
  cp "${OVMF_VARS_SRC}" "${VARS}"
  rm -f "${SER}"
  set +e
  timeout 15 qemu-system-x86_64 \
    -drive if=pflash,format=raw,readonly=on,file="${OVMF_CODE}" \
    -drive if=pflash,format=raw,file="${VARS}" \
    -drive format=raw,file=fat:rw:"${ESP}" \
    -device isa-debug-exit,iobase=0xf4,iosize=0x04 \
    -serial file:"${SER}" -display none -no-reboot -m 256M
  rc=$?
  set -e
  out="$(tr '\r\n' ' ' < "${SER}" 2>/dev/null || true)"
  printf 'uefi mode=%-8s expect=%s got=%s out=%s\n' "${name}" "${expect}" "${rc}" "${out}"
  if [[ "${rc}" -ne "${expect}" ]]; then
    echo "FAIL: uefi mode=${name} expected ${expect}, got ${rc}" >&2
    exit 1
  fi
  if [[ "${name}" == "win_con" && "${out}" != *"HELLO RUSTNT WIN"* ]]; then
    echo "FAIL: uefi mode=win_con missing expected WriteFile output" >&2
    exit 1
  fi
done

echo "PASS: all ${#MODES[@]} UEFI->Win PE32+ modes verified under OVMF."
