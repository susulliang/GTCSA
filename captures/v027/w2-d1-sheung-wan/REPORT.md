# D1 Sheung Wan — v0.2.7 Wave 2 bundle

- Branch: `v027/w2-d1-sheung-wan`
- Base: `v027/w1-integration-2` = `f3c4ca4`
- Scope: `assets/maps/hk_downtown/plan_v0217/districts/sheung_wan/**` only
- Environment: CPU-only host (no `/dev/dri`, no Vulkan). Engine captures are
  **environment-skipped**; evidence here is structural vector.

## Result

| item | before | after |
|---|---:|---:|
| parcels with a ledger frontage edge | 0 / 11 | **11 / 11** |
| parcels inside the 12 m build-to tolerance | 8 / 11 | **11 / 11** |
| eligible / served frontage | 0 / 0 m | **277.23 / 277.23 m** |
| served share | 0 % | **100.0 %** |
| fallback share | 100 % | **0.0 %** |
| longest blank run | 96.0 m (fixture) | **12.00 m** |
| frontage door sockets | 0 resolving | **28** |
| legacy doors | 0 / 37 resolving | 8 street / 26 set-back / 3 internal |
| party walls | 0 pairs | **1 pair / 71.00 m** |
| max build-to | no line | **8.59 m** |
| silhouettes | 4 | **9** |

Three parcels were re-cut because they sat beyond the engine's 12 m frontage
tolerance: `service_podium_b` (27.00 m), `market_edge_podium` (15.00 m),
`waterfront_bay` (13.24 m). Areas changed as follows; no height changed:

| parcel | area before → after |
|---|---:|
| `service_podium_b` | 2 016 → 3 150 m² |
| `market_edge_podium` | 1 792 → 2 982 m² |
| `waterfront_bay` | 2 176 → 2 264.37 m² |

The 10 m gap between the two service podiums is a 710 m² `rear_infill_wing`
(`MidRiseInfill`) attached to `market_edge_podium`, not a new parcel. Parcel
count stays 11, so the compiler's pinned 39-district-parcel count is unchanged.

## Gate

- `python3 tools/validate_plan_v0217.py` → `result: OK` (see `validate.txt`)
- `python3 tools/export_plan_v0217_svg.py --check` → `plan vectors OK (11 files, byte-identical)` (see `exporter.txt`)
- `python3 assets/maps/hk_downtown/plan_v0217/districts/sheung_wan/verify.py --evidence` → **860 checks, 0 failed** (see `verify.txt`)
- No `gate_release`, tag, version bump or Rust edit.

## Evidence

- `frontage_plan.svg` — 8 chunk panels; ledger streets, frontage runs, sockets, party walls, build-to leaders.
- `frontage_section.svg` — per-parcel sections at the 0.10 m support datum, wall at build-to, 2.0–2.4 m door void.
- `before/district.json` — Wave 1 baseline used for every before number.
- `before/inputs.sha256` — district + ledger digests at audit start.

## Blockers the city generator must know

1. Only `frontage.run_interval_m` is street-facing; the rest of the polygon edge
   is rear/interior. Do not detail the full edge. Examples: `west_terrace` 8.52 m,
   `waterfront_bay` 9.09 m, `north_market_row` 26.01 m.
2. Use `frontage.sockets` (28) as street doors. 26/37 legacy W3 entrances are
   >12 m from a sidewalk; they are forecourt/public-space doors, not street doors.
3. Only `service_podium_b` threshold:2 and `market_edge_podium` threshold:3 touch
   their walls. Other W0 thresholds are 0.6–27 m off the authored walls and were
   not moved (out of district scope).
4. The re-cut wings sit over `residual_terrain`; clip residual under the new
   footprints before meshing.
5. `district_plan.rs:8468` pins `BASELINE_DIGEST` for the compiled world fixture.
   This data change alters it; the compiler owner must re-baseline. No Rust file
   was edited here.
6. `district_plan.rs` parses but does not yet consume `frontage`; the W1 consumer
   must read it before city-wide generation.
