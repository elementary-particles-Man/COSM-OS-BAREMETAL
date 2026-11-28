# VirtIO wrap evidence

- Probe feature: `storage-qemu-virtio-wrap-probe`
- Device images: three disposable 512 MiB raw images under `/tmp/cosm-wrap-6HP2Jo`
- Logical requests: 65,540 3N requests
- Device completions per replica: 196,620 (write, flush, readback per logical request)
- Serial evidence: `WRAP_PROGRESS sequence=65535`, `sequence=65536`, `WRAP_COMPLETE requests=65540 replicas=3`
- Devices: bus 0 slots 2, 3, 4
- Each device logged available and used `65535 -> 0` transitions.
- Host verification: 65,540 blocks per image, all deterministic patterns matched.
- Host content SHA256 for each image's verified blocks: `4983e2b3984402fea0045450b2e5b9c78f2bedcd21206b3372a89d51d7d8cadd`
- Filtered raw serial evidence: `/tmp/cosm-wrap-evidence-04.log`

The first host verifier attempt used an incorrect model of `u8::rotate_left(1)` and was rejected. The corrected independent verifier matched all blocks.
