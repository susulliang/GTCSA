# Photo -> Facade -> Building Model Workflow

Reusable procedure for turning real-world Chongqing CBD reference photography into
grounded, multi-material, destructible hero landmark buildings using
[`crates/GTCSA/src/city_chunks/hero_building.rs`](../crates/GTCSA/src/city_chunks/hero_building.rs).

## 1. Decompose the Reference Photo
Identify and record four layers before writing code:
1. **Massing / Corner Grammar**: Rectangular block vs. **45° chamfered corner** facing the
   Liberation Monument with two street-parallel flanking wings (`Minquan Rd` / `Zourong Rd`).
2. **Primary Relief**: Stepped ziggurat crowns, cantilevered cornices, recessed multi-storey
   portals (e.g., ICBC atrium), or angled/fanned curtain-wall panels (e.g., Times Square sails).
3. **Secondary Articulation**: Vertical louver fins, billboard cabinet frames, mullions,
   threshold sills, and soffit lighting strips.
4. **Surface / Material Families**: Stone cladding, dark bronze/anodized metal, low-iron glass,
   colored curtain glass, or emissive display/signage panels.

## 2. Build the `ChamferedCornerSpec`
Construct the three linked orthonormal wing frames in one call:
```rust
let spec = ChamferedCornerSpec {
    center,
    face_dir: monument - center,
    front_w,
    left_len,
    right_len,
    wing_angle_rad: std::f32::consts::FRAC_PI_4, // 45° corner -> orthogonal street wings
};
let (front, left, right) = spec.frames();
```

## 3. Compose 3D Geometry with Kit Primitives
Prefer solid 3D blocks over flat parallax textures (avoid stacked side-view artifacts):
- `push_wing_box` — Structural piers, wings, cornices, plinths, and soffits.
- `push_angled_panel` — Overlapping fanned/tilted curtain-wall sails.
- `push_recessed_portal` — Deeply carved bank/mall entrances with jambs, deep lintel, recessed glass, and mullions.
- `push_louver_fins` — Repeating vertical metallic/stone fins.
- `push_framed_billboard` — Unlit cabinet housing around LED screens & brand billboards.
- `push_stepped_crown` — Multi-tier ziggurat setback crowns.

## 4. Register Materials & Demolition
- Group geometry by PBR family (`cq_monument_granite`, `cq_painted_metal`, `cq_apple_metal`,
  `cq_apple_glass`, `cq_lamp_enamel`, `cq_hero_*`).
- Run `repair_winding` and `reproject_uvs` in metres so texel density stays consistent.
- Ensure every returned `PropMesh` resolves through `cbd_demolition.rs`.

## 5. Verify Visually & Run Tests
- Run `cargo test -p GTCSA --bin GTCSA geography_cq::tests`.
- Capture matched `--screenshot` views (frontal, 45° corner oblique, and street-level threshold)
  and inspect side-by-side against the reference photos.
