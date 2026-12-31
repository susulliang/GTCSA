# v0.2.7 W1 integration-2 — QA handoff

**Branch:** `v027/w1-integration-2`
**Integration SHA:** `b0433cf` (eight lanes + Rendering's `9b475ee` slice export;
this evidence directory is committed on top).
Base `main` = `5ab8030`. No tag, no version bump.

## Frozen slice identifiers

| item | id |
|---|---|
| slice | `hk026:slice:wan_chai:r5_service_east` |
| chunks | `hk026:chunk:4,1`, `hk026:chunk:5,1` (54 others confined) |
| slice owners | `hk026:parcel:wan_chai:megablock_east`, `hk026:parcel:wan_chai:workshop_east` |
| retired legacy lots | `v023/lot/4,1/0`, `v024/lot/fill/4_1_5`, `v023/lot/5,1/1` |
| claimed surface | `hk026:surface:wan_chai:carriageway_r5_west` (edge `hk026:edge:R5`) |
| frozen contract | `captures/v027/w1-overlay/inputs/surfaces.json` |
| slice export | `captures/v027/slice/slice_build.json` (`v027.slice_build.v1`, byte-identical to Rendering's dump) |
| plan dataset | 56 blocks, 1,084 surfaces, 183 owners, 0 unowned cells |

## Census: two scopes, both asserted

| chunk | whole chunk (integration pin) | slice-owned (QA dump) | non-slice lots in chunk |
|---|---|---|---|
| `(4,1)` | 7,643 high / 898 HLOD | 5,867 high / 70 HLOD | 9 of 11 lots |
| `(5,1)` | 4,665 high / 1,044 HLOD | 1,905 high / 26 HLOD | 13 of 14 lots |

Measured check: slice owners sum to 4,996 (megablock 764 + 4,160 + 72) plus
2,776 (workshop 194 + 2,498 + 84) = **7,772 = 5,867 + 1,905**. The whole-chunk
pin is authoritative for the integration/confinement test; the dump is
authoritative for the slice's own geometry. They do not disagree.

## Overlay pose commands

```
GTCSA_BUILD_SHA=$(git rev-parse HEAD) cargo run -p GTCSA --bin GTCSA -- \
  --v027-overlay-cpu \
  --v027-overlay-manifest captures/v027/w1-overlay/poses.json \
  --v027-overlay-slice captures/v027/w1-overlay/inputs/surfaces.json \
  --v027-overlay-capture /tmp/v027-overlay-<tag> \
  --v027-overlay-size 960x540
```

| pose | eye / yaw / pitch | answer |
|---|---|---|
| P2 near lane | `(668,1.8,228)`, −90°, −15° | apron 0.140 m → asphalt 0.105 m, no building |
| P4 R5 carriageway | `(598,1.8,148)`, −90°, −15.46° | asphalt 0.101 m on `carriageway_r5_west`, edge `R5`, no parcel/building |

## Wave gate

```
tools/gate_wave.sh --base 5ab8030
python3 tools/validate_plan_v0217.py
python3 tools/export_plan_v0217_svg.py --check
```

Expected: gate `PASS` 12/12; validator `result: OK` (56 / 1,084 / 183 / 0);
exporter `plan vectors OK (11 files, byte-identical)`.

## Slice tests

```
cargo test -p GTCSA --bin GTCSA city_chunks::slice_build::slice_build_tests
cargo test -p GTCSA --bin GTCSA city_chunks::district_plan::tests
cargo test -p GTCSA --bin GTCSA v027_section_tests
cargo test -p GTCSA --bin GTCSA v027_overlay::tests
```
