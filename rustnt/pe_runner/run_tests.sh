#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN="${SCRIPT_DIR}/target/x86_64-unknown-none/release/pe_runner"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT
ELF32="${TMP_DIR}/pe_runner_32.elf"
SER="${TMP_DIR}/serial.txt"

MODES=(
  "asm:33"
  "rust_asm:35"
  "pe:37"
  "loader:39"
  "tls_cb:41"
  "reloc:43"
  "iat:45"
  "win_con:47"
)

for entry in "${MODES[@]}"; do
  name="${entry%%:*}"
  expect="${entry##*:}"
  PE_RUNNER_MODE="${name}" cargo +nightly build --release \
    --manifest-path "${SCRIPT_DIR}/Cargo.toml" \
    --target x86_64-unknown-none --quiet 2>/dev/null
  objcopy -O elf32-i386 "${BIN}" "${ELF32}"
  rm -f "${SER}"
  set +e
  timeout 5 qemu-system-x86_64 -kernel "${ELF32}" \
    -device isa-debug-exit,iobase=0xf4,iosize=0x04 \
    -serial file:"${SER}" -display none -no-reboot -m 128M
  rc=$?
  set -e
  out="$(tr '\r\n' ' ' < "${SER}" 2>/dev/null || true)"
  printf 'mode=%-8s expect=%s got=%s out=%s\n' "${name}" "${expect}" "${rc}" "${out}"
  if [[ "${rc}" -ne "${expect}" ]]; then
    echo "FAIL: mode=${name} expected ${expect}, got ${rc}" >&2
    exit 1
  fi
  if [[ "${name}" == "win_con" && "${out}" != *"HELLO RUSTNT WIN"* ]]; then
    echo "FAIL: mode=win_con missing expected WriteFile output" >&2
    exit 1
  fi
done

echo "PASS: all ${#MODES[@]} pe_runner modes verified in 64-bit long mode."
