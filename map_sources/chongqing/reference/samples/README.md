# Committed samples — provenance, licence, digests

Two images, ~690 KB total. Both licences clearly permit redistribution with attribution,
so they are committed. Everything else in the Chongqing reference package is linked, not
copied (see `../imagery-sources.md`).

Verify at any time:

```sh
cd map_sources/chongqing/reference
sha256sum samples/satellite/*.jpg samples/terrain/*.png
```

---

## 1. `satellite/modis-truecolor_2025-11-28_520.jpg`

| Field | Value |
|---|---|
| Content | MODIS Terra corrected-reflectance true colour, regional view of the Yuzhong peninsula and the Jialing / Yangtze confluence |
| Extent | 29.42–29.70 N, 106.38–106.73 E |
| Scene date | 2025-11-28 (clear-sky dry-season date chosen from a sampled window, Oct 2025 – Feb 2026) |
| Resolution | 250 m native; delivered as 520 × 520 px |
| Size | 39,325 bytes |
| SHA-256 | `7155a925e998ad4f82814da4bec8e6de6e0a4fc51b3a47bb421043a6adab789a` |
| Producer | NASA EOSDIS GIBS (Global Imagery Browse Services) / Worldview |
| Licence | **Public domain** (NASA Earthdata content is not copyrighted) |
| Attribution | "NASA EOSDIS GIBS / Worldview, MODIS Terra Corrected Reflectance, 2025-11-28" |
| Modification | Mild 2–98 percentile contrast stretch applied for legibility. No resampling beyond the WMS request, no compositing, no inpainting |
| Redistribution | Unrestricted |

Retrieval (no authentication):

```sh
curl -o modis-truecolor_2025-11-28_520.jpg \
  "https://gibs.earthdata.nasa.gov/wms/epsg4326/best/wms.cgi?SERVICE=WMS&REQUEST=GetMap\
&VERSION=1.3.0&LAYERS=MODIS_Terra_CorrectedReflectance_TrueColor&CRS=EPSG:4326\
&BBOX=29.42,106.38,29.70,106.73&WIDTH=520&HEIGHT=520&FORMAT=image/jpeg&TIME=2025-11-28"
```

Use: regional context only — it shows the peninsula silhouette, the two rivers and the
general green/built-up split. It is far too coarse for block-level work. Do not upscale it
and do not treat it as a basemap.

---

## 2. `terrain/copernicus-dem-hillshade_1100.png`

| Field | Value |
|---|---|
| Content | Hillshade of the Copernicus DEM GLO-30 surface model over the Yuzhong peninsula |
| Extent | 106.50–106.62 E, 29.53–29.61 N |
| Resolution | 30 m DSM (1 arc-second); rendered at 1100 × 755 px |
| Size | 653,319 bytes |
| SHA-256 | `ac9cfa52b9ba34c6b7a093127d334cf440d7a988c4d6f50519665a5f248d448c` |
| Source tile | `Copernicus_DSM_COG_10_N29_00_E106_00_DEM.tif` (46,677,899 bytes) |
| Producer | ESA / Copernicus DEM GLO-30, 2021 release, distributed via AWS Open Data |
| Licence | **Free and open, attribution required** (Copernicus DEM licence) |
| Attribution | "© ESA, Copernicus DEM GLO-30 (2021), accessed via AWS Open Data; hillshade rendered by GTCSA" |
| Modification | Hillshade (azimuth 315°, altitude 45°) with 3× vertical exaggeration, subtle hypsometric tint, resampled with Lanczos. Credit strip burned in |
| Redistribution | Allowed with attribution |

Retrieval and render:

```sh
curl -o copdem.tif \
  "https://copernicus-dem-30m.s3.amazonaws.com/Copernicus_DSM_COG_10_N29_00_E106_00_DEM/Copernicus_DSM_COG_10_N29_00_E106_00_DEM.tif"
# then: window 106.50-106.62 E / 29.53-29.61 N, np.gradient slope/aspect, standard
# hillshade formula, 3x z-exaggeration, Pillow resize. Full script in the task log;
# regenerate on request rather than committing a 47 MB source tile.
```

### How to read it

- The **dark, flat channels** are the Yangtze (south-east) and the Jialing (north-west),
  meeting at the east tip. Their width and the tightness of the bend are the two things
  the plan diagram cannot convey.
- The **bright, crumpled ridge** in the middle is the Eling–Pipa Shan high ground. Its
  crest is continuous and walkable; both river-facing skirts are steep.
- The **speckled texture** inside the built-up areas is the DSM picking up roofs and tower
  tops, not noise. That is why point samples inside the CBD read high (Jiefangbei reads
  278 m against a published 249 m), while open ground matches (Pipa Shan 339 m against a
  published 340 m; Nanbin Rd 204 m).
- **Use it for slope, ridge lines and district extents. Do not use it for street
  elevation or as a height map for collision.**

---

## Licence summary

| File | Licence | Commit? | Attribution required in shipped build? |
|---|---|---|---|
| MODIS true colour | Public domain (NASA) | yes | No, but credited here as good practice |
| Copernicus DEM hillshade | Free/open, attribution | yes | **Yes** — "© ESA, Copernicus DEM GLO-30" if the map is ever shown publicly with this data |

No photo, screenshot, game asset or proprietary basemap is committed anywhere in this
directory.
