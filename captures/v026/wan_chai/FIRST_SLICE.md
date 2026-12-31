# D4 Wan Chai — first playable slice handoff

Handoff target: coordinator / G, so the D3–D4 and D4–D5 port pairs can start before
the last of the 20 chunks is dressed.
Branch `v026/w3-d4-wan-chai`, cut from `5d4e42f47e202809594ef758c18589cfd44e5682`
(prerequisite `a900c85`, both commits present and verified).

This slice is the four chunks that carry the authored parcels plus the protected
valley; the remaining 16 chunks are detailed afterwards in
`../../assets/maps/hk_downtown/plan_v0217/districts/wan_chai/district.json`.

## Slice footprint

| chunk | rect XZ (m) | role | masses (W3 recipe ids) | doors |
|---|---|---|---|---|
| `hk026:chunk:3,0` | `[384,0,512,128]` | U1 east landing / valley west | `perforated_megablock` 1 (megablock_west), `stepped_terrace` 1, `recessed_service_base` 1 | 6 |
| `hk026:chunk:4,0` | `[512,0,640,128]` | valley floor / R2 frontage | `perforated_megablock` 1 (megablock_east), `stepped_terrace` 1, `recessed_service_base` 1 | 7 |
| `hk026:chunk:4,1` | `[512,128,640,256]` | low workshops between towers | `recessed_service_base` 2 (workshop_west, workshop_east), `stepped_terrace` 1 | 6 |
| `hk026:chunk:6,1` | `[768,128,896,256]` | R3/R5 transit node | `perforated_megablock` 1 (megablock_r3r5), `crescent_podium` 1 | 5 |

The 108 × 102 m `long_valley` open space (`[496,40]..[600,142]`, 10,608 m²) is unchanged and
unbridged; the only above-grade link is the level 28.3 m door-to-door deck from the
`workshop_east` upper door to the `megablock_east` south-upper door at +7 m. The 6.9 m climb
from the street is a block-core stair (42 m, 16.4 %), not a second span.

## Playable proof for this slice

| proof | route / pose | status |
|---|---|---|
| curved approach, another car stays on the asphalt | drive `u1_ramp_east` S0→S3; observe R2 from `--cam-pos 650,7.8,50 --cam-yaw -2.01 --cam-pitch -0.25` | environment-skipped (no GPU/Vulkan, no engine run) |
| walk between two blocks above grade | S5 `--cam-pos 620,8.7,145 --cam-yaw 0.5191 --cam-pitch 0` on the +7 m link | CPU vector greybox only |
| cross underneath | S6 `--cam-pos 640,1.8,180 --cam-yaw 1.0603 --cam-pitch 0` at grade | CPU vector greybox only |
| signs / LODs from both sides | S4 `--cam-pos 650,1.8,100 --cam-yaw -0.588` (valley side) and S6 above (south side); signs-on/signs-off pair in the pose manifest | environment-skipped |

Reference pose (kickoff, `target_look/targetlook3.tiff`, sha256
`9c51ae4e3a9c566bd6c034cdd2cef79548e70c9505cf1bddf4fd8c7e22e9a198`):
`--cam-pos 430,1.7,150 --cam-yaw 2.43 --cam-pitch 0.18`. The ochre perforated block
with the white `01`, the teal bracing and the sweeping guideway over the darker road
are the visible facts behind this slice; the long valley gap between the towers is the
inference that the slice protects.

## Slice cost (proposal from the W3 kit census, not an engine measurement)

| chunk | high tris | HLOD tris | high batches | signs |
|---|---:|---:|---:|---:|
| `3,0` | 2,484 | 108 | 9 | 9 |
| `4,0` | 2,484 | 108 | 9 | 9 |
| `4,1` | 2,040 | 96 | 8 | 9 |
| `6,1` | 1,848 | 60 | 9 | 7 |
| **slice total** | **8,856** | **372** | **max 9/chunk** | **34** |

Envelope note: the slice hot chunk is 2,484 high tris / 108 HLOD tris / 9 batches,
well inside the 1,500-triangle per-parcel HLOD budget (the 108 is spread over three
parcels) and the 64-submission high-batch budget.

## What the coordinator can start now

- D3–D4 pair: the two signed seams at `x = 384` are unchanged
  (`walk-primary` at `z = 124`, ground; `road` R2 at `z = -2.5094`); the U1 upper seam
  stays staged and is not used.
- D4–D5 pair: the `wc_ml_ramp` road seam at `(700.4444, 3.7778, 384.0)` and the two
  stairs stay unchanged; R5 remains staged and is not used.
