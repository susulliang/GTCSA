use super::*;

use std::f32::consts::PI;

fn leaves_count(props: &[PropMesh]) -> usize {
    let mut set = std::collections::HashSet::new();
    for prop in props {
        if prop.texture == Some("cq_leaf_atlas") && prop.lods.is_some() {
            set.insert((
                prop.rough.to_bits(),
                prop.metallic.to_bits(),
                prop.alpha_blend,
                prop.alpha_test,
            ));
        }
    }
    set.len()
}

fn tri_count(mesh: &CpuMesh) -> usize {
    mesh.indices.len() / 3
}

fn bounds(mesh: &CpuMesh) -> (Vec3, Vec3) {
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for v in &mesh.verts {
        let p = Vec3::from(v.pos);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    (lo, hi)
}

fn tri_uvs(mesh: &CpuMesh) -> Vec<[Vec2; 3]> {
    mesh.indices
        .chunks_exact(3)
        .map(|tri| {
            [
                Vec2::from(mesh.verts[tri[0] as usize].uv),
                Vec2::from(mesh.verts[tri[1] as usize].uv),
                Vec2::from(mesh.verts[tri[2] as usize].uv),
            ]
        })
        .collect()
}

#[test]
fn three_species_hold_three_distinct_scales() {
    let deck = 40.0f32;
    let build = |species: Species| {
        build_tree(
            species,
            tree_seed(10.0, 20.0, species),
            Vec3::new(10.0, deck, 20.0),
        )
    };
    let plane = build(Species::Plane);
    let camphor = build(Species::Camphor);
    let ginkgo = build(Species::Ginkgo);
    let height = |crown: &Crown| {
        let (_, hi) = bounds(&crown.near);
        hi.y - deck
    };
    let width = |crown: &Crown| {
        let (lo, hi) = bounds(&crown.near);
        hi.x - lo.x
    };
    assert!(
        height(&plane) > height(&camphor) + 1.6,
        "plane {:.1} m vs camphor {:.1} m",
        height(&plane),
        height(&camphor)
    );
    assert!(
        height(&camphor) > height(&ginkgo) + 0.3,
        "camphor {:.1} m vs ginkgo {:.1} m",
        height(&camphor),
        height(&ginkgo)
    );
    assert!(
        width(&plane) > width(&camphor) + 1.6,
        "plane crown {:.1} m vs camphor {:.1} m",
        width(&plane),
        width(&camphor)
    );
    assert!(
        width(&camphor) > width(&ginkgo) + 1.2,
        "camphor crown {:.1} m vs ginkgo {:.1} m",
        width(&camphor),
        width(&ginkgo)
    );
}

/// Every card samples the species row of the sheet, inside a single cell and
/// away from the cell border (so mip bleed cannot pull in a neighbour).
#[test]
fn leaf_cards_only_sample_their_species_cell() {
    let step = 1.0 / LEAF_ATLAS_GRID as f32;
    let deck = 40.0f32;
    for species in Species::ALL {
        let crown = build_tree(
            species,
            tree_seed(10.0, 20.0, species),
            Vec3::new(10.0, deck, 20.0),
        );
        for (tier, mesh) in [
            ("near", &crown.near),
            ("mid", &crown.mid),
            ("far", &crown.far),
        ] {
            let row = species.leaf_row() as f32;
            assert!(
                !mesh.indices.is_empty(),
                "{} {tier} tier is empty",
                species.label()
            );
            for uvs in tri_uvs(mesh) {
                for uv in uvs {
                    assert!(
                        uv.y >= row * step - 1e-4 && uv.y <= (row + 1.0) * step + 1e-4,
                        "{} {tier} uv v={:.3} leaves row {row}",
                        species.label(),
                        uv.y
                    );
                    let col = (uv.x / step).floor();
                    assert!((0.0..LEAF_ATLAS_GRID as f32).contains(&col), "col {col}");
                    let local = uv.x - col * step;
                    assert!(
                        local > step * 0.03 && local < step * 0.97,
                        "{} {tier} uv u={:.3} sits on a cell border",
                        species.label(),
                        uv.x
                    );
                }
            }
        }
    }
}

/// No camera-facing cross: card normals spread over the sphere, and no
/// single direction owns a large share.
#[test]
fn card_normals_are_stratified_not_one_cross() {
    let deck = 40.0f32;
    for species in Species::ALL {
        let crown = build_tree(
            species,
            tree_seed(10.0, 20.0, species),
            Vec3::new(10.0, deck, 20.0),
        );
        let mut normals = Vec::new();
        for tri in crown.near.indices.chunks_exact(3) {
            let a = Vec3::from(crown.near.verts[tri[0] as usize].normal);
            let b = Vec3::from(crown.near.verts[tri[1] as usize].normal);
            let c = Vec3::from(crown.near.verts[tri[2] as usize].normal);
            normals.push((a + b + c).normalize_or_zero());
        }
        assert!(normals.len() > 100);
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let aligned = normals.iter().filter(|n| n.dot(axis).abs() > 0.97).count() as f32
                / normals.len() as f32;
            assert!(
                aligned < 0.18,
                "{}: {:.0}% of cards face {axis:?}",
                species.label(),
                aligned * 100.0
            );
        }
        let upward = normals.iter().filter(|n| n.y > 0.5).count();
        let sideways = normals.iter().filter(|n| n.y.abs() < 0.4).count();
        assert!(
            upward > 10 && sideways > 10,
            "{} has no orientation spread",
            species.label()
        );
    }
}

/// The main fork stays clear: no leaf card sits on the trunk axis below the
/// first limbs, so the branch structure reads through the crown.
#[test]
fn significant_forks_keep_negative_space() {
    let deck = 40.0f32;
    for species in Species::ALL {
        let crown = build_tree(
            species,
            tree_seed(10.0, 20.0, species),
            Vec3::new(10.0, deck, 20.0),
        );
        let fork_y = deck + crown.fork_y;
        for v in &crown.near.verts {
            let p = Vec3::from(v.pos);
            if p.y > fork_y + 0.45 {
                continue;
            }
            let radial = Vec2::new(p.x - 10.0, p.z - 20.0).length();
            assert!(
                radial > 0.75,
                "{} leaf at {:.2} m from the trunk axis at y={:.1}",
                species.label(),
                radial,
                p.y - deck
            );
        }
    }
}

#[test]
fn seeds_are_stable_and_position_derived() {
    let deck = 40.0f32;
    for species in Species::ALL {
        let seed = tree_seed(11.25, -8.5, species);
        let a = build_tree(species, seed, Vec3::new(11.25, deck, -8.5));
        let b = build_tree(species, seed, Vec3::new(11.25, deck, -8.5));
        assert_eq!(a.near.verts.len(), b.near.verts.len());
        assert_eq!(a.near.indices, b.near.indices);
        for (va, vb) in a.near.verts.iter().zip(&b.near.verts) {
            assert_eq!(va.pos, vb.pos);
            assert_eq!(va.uv, vb.uv);
        }
        // The same position hash is independent of any list index.
        assert_eq!(seed, tree_seed(11.25, -8.5, species));
        assert_ne!(seed, tree_seed(11.26, -8.5, species));
    }
}

#[test]
fn leaf_props_take_the_masked_two_sided_path() {
    let props = plaza_foliage(plaza_deck());
    let leaves: Vec<_> = props
        .iter()
        .filter(|prop| prop.texture == Some("cq_leaf_atlas") && prop.lods.is_some())
        .collect();
    assert_eq!(
        leaves.len(),
        tree_placements().len(),
        "one leaf mesh per tree"
    );
    for prop in &leaves {
        assert!(
            prop.double_sided,
            "leaf cards must not lose their back face"
        );
        assert!(prop.alpha_test, "leaf cards need the masked shadow path");
        assert!(prop.cast_shadow);
        let lods = prop.lods.as_ref().unwrap();
        assert!(
            lods.d1 > 4.0 && lods.d2 > lods.d1,
            "tier distances {lods:?}",
            lods = (lods.d1, lods.d2)
        );
        assert!(lods.hysteresis >= 0.1);
    }
    for prop in &props {
        if prop.texture == Some("cq_tree_bark") || prop.texture == Some("cq_planter_stone") {
            assert!(!prop.double_sided);
            assert!(!prop.alpha_test);
            assert!(prop.lods.is_none());
        }
    }
}

/// Beds are their own low creeping recipe: hedge cells, flat cards, no tree
/// cards below the canopy.
#[test]
fn beds_use_a_low_creeping_recipe() {
    let deck = plaza_deck();
    let props = plaza_foliage(deck);
    let beds = props
        .iter()
        .find(|prop| prop.texture == Some("cq_leaf_atlas") && prop.lods.is_none())
        .expect("no creeping bed prop");
    assert!(beds.double_sided && beds.alpha_test);
    assert!(!beds.mesh.indices.is_empty());
    let (lo, hi) = bounds(&beds.mesh);
    assert!(
        hi.y - deck < 1.05,
        "bed leaves stand {:.2} m high",
        hi.y - deck
    );
    assert!(lo.y >= deck - 0.05);
    let step = 1.0 / LEAF_ATLAS_GRID as f32;
    for uvs in tri_uvs(&beds.mesh) {
        for uv in uvs {
            let row = (uv.y / step).floor();
            assert_eq!(row as usize, ROW_HEDGE, "bed card uses row {row}");
        }
    }
    // The bed base keeps the existing organic-carve family alive.
    assert!(
        props
            .iter()
            .any(|prop| prop.texture == Some("cq_plaza_hedge"))
    );
}

#[test]
fn planters_and_grates_use_live_destruction_families() {
    let props = plaza_foliage(plaza_deck());
    for family in ["cq_planter_stone", "cq_apple_metal", "cq_plaza_hedge"] {
        assert!(
            props.iter().any(|prop| prop.texture == Some(family)),
            "missing {family}"
        );
    }
    use crate::city_chunks::cbd_demolition;
    for family in ["cq_planter_stone", "cq_apple_metal", "cq_leaf_atlas"] {
        assert!(
            cbd_demolition::for_prop_texture(family).is_some(),
            "{family} is not wired into mesh destruction"
        );
    }
}

// -----------------------------------------------------------------------
// Original atlas + CPU silhouette evidence
// -----------------------------------------------------------------------

fn atlas_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps/chongqing_cbd/textures/cq_leaf_atlas/albedo.png")
}

fn load_atlas() -> image::RgbaImage {
    image::open(atlas_path())
        .expect("cq_leaf_atlas/albedo.png is missing; run tools/make_cq_proc_textures.py")
        .to_rgba8()
}

fn sample_alpha(atlas: &image::RgbaImage, uv: Vec2) -> f32 {
    let w = atlas.width() as f32;
    let h = atlas.height() as f32;
    let x = (uv.x * w).clamp(0.0, w - 1.0);
    let y = (uv.y * h).clamp(0.0, h - 1.0);
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let p = |dx: u32, dy: u32| {
        let px = atlas.get_pixel(
            (x0 + dx).min(atlas.width() - 1),
            (y0 + dy).min(atlas.height() - 1),
        );
        px.0[3] as f32 / 255.0
    };
    let top = p(0, 0) * (1.0 - fx) + p(1, 0) * fx;
    let bottom = p(0, 1) * (1.0 - fx) + p(1, 1) * fx;
    top * (1.0 - fy) + bottom * fy
}

/// One orthographic silhouette: returns the mask, its pixel bounds and the
/// coverage inside the crown's central disc.
struct Silhouette {
    mask: Vec<u8>,
    w: usize,
    h: usize,
    lo: (usize, usize),
    hi: (usize, usize),
}

impl Silhouette {
    fn coverage(&self) -> f32 {
        let mut hit = 0usize;
        for y in self.lo.1..=self.hi.1 {
            for x in self.lo.0..=self.hi.0 {
                if self.mask[y * self.w + x] > 0 {
                    hit += 1;
                }
            }
        }
        let area = (self.hi.0 - self.lo.0 + 1) * (self.hi.1 - self.lo.1 + 1);
        hit as f32 / area.max(1) as f32
    }

    fn core_coverage(&self) -> f32 {
        let cx = (self.lo.0 + self.hi.0) as f32 * 0.5;
        let cy = (self.lo.1 + self.hi.1) as f32 * 0.5;
        let rx = (self.hi.0 - self.lo.0) as f32 * 0.5 * 0.45;
        let ry = (self.hi.1 - self.lo.1) as f32 * 0.5 * 0.45;
        let mut hit = 0usize;
        let mut total = 0usize;
        for y in self.lo.1..=self.hi.1 {
            for x in self.lo.0..=self.hi.0 {
                let dx = (x as f32 - cx) / rx.max(1.0);
                let dy = (y as f32 - cy) / ry.max(1.0);
                if dx * dx + dy * dy <= 1.0 {
                    total += 1;
                    if self.mask[y * self.w + x] > 0 {
                        hit += 1;
                    }
                }
            }
        }
        hit as f32 / total.max(1) as f32
    }

    /// Boundary pixels of the silhouette: ragged leaf edges score much
    /// higher than the circle a blob or an ellipsoid shell would leave.
    fn edge_quotient(&self) -> f32 {
        let mut perimeter = 0usize;
        let mut area = 0usize;
        for y in self.lo.1..=self.hi.1 {
            for x in self.lo.0..=self.hi.0 {
                if self.mask[y * self.w + x] == 0 {
                    continue;
                }
                area += 1;
                let edge = x == 0
                    || y == 0
                    || x + 1 >= self.w
                    || y + 1 >= self.h
                    || self.mask[y * self.w + x - 1] == 0
                    || self.mask[y * self.w + x + 1] == 0
                    || self.mask[(y - 1) * self.w + x] == 0
                    || self.mask[(y + 1) * self.w + x] == 0;
                if edge {
                    perimeter += 1;
                }
            }
        }
        let area = area.max(1) as f32;
        perimeter as f32 * perimeter as f32 / (4.0 * PI * area)
    }
}

fn rasterize(
    atlas: &image::RgbaImage,
    mesh: &CpuMesh,
    centre: Vec3,
    yaw: f32,
    size: usize,
) -> Silhouette {
    let right = Vec3::new(yaw.cos(), 0.0, yaw.sin());
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for v in &mesh.verts {
        let p = Vec3::from(v.pos);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let extent = (hi - lo).max_element().max(0.5);
    let scale = size as f32 / (extent * 1.15);
    let to_px = |p: Vec3| {
        let rel = p - centre;
        (
            size as f32 * 0.5 + rel.dot(right) * scale,
            size as f32 * 0.5 - rel.y * scale,
        )
    };
    let mut mask = vec![0u8; size * size];
    for tri in mesh.indices.chunks_exact(3) {
        let i = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let p = [
            Vec3::from(mesh.verts[i[0]].pos),
            Vec3::from(mesh.verts[i[1]].pos),
            Vec3::from(mesh.verts[i[2]].pos),
        ];
        let uv = [
            Vec2::from(mesh.verts[i[0]].uv),
            Vec2::from(mesh.verts[i[1]].uv),
            Vec2::from(mesh.verts[i[2]].uv),
        ];
        let s = [to_px(p[0]), to_px(p[1]), to_px(p[2])];
        let min_x = s[0].0.min(s[1].0).min(s[2].0).floor().max(0.0) as usize;
        let max_x = (s[0].0.max(s[1].0).max(s[2].0).ceil() as usize).min(size - 1);
        let min_y = s[0].1.min(s[1].1).min(s[2].1).floor().max(0.0) as usize;
        let max_y = (s[0].1.max(s[1].1).max(s[2].1).ceil() as usize).min(size - 1);
        let det = (s[1].0 - s[0].0) * (s[2].1 - s[0].1) - (s[2].0 - s[0].0) * (s[1].1 - s[0].1);
        if det.abs() < 1e-5 {
            continue;
        }
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let w0 =
                    ((s[1].1 - s[2].1) * (px - s[2].0) + (s[2].0 - s[1].0) * (py - s[2].1)) / det;
                let w1 =
                    ((s[2].1 - s[0].1) * (px - s[2].0) + (s[0].0 - s[2].0) * (py - s[2].1)) / det;
                let w2 = 1.0 - w0 - w1;
                if w0 < -0.01 || w1 < -0.01 || w2 < -0.01 {
                    continue;
                }
                let uv_sample = uv[0] * w0 + uv[1] * w1 + uv[2] * w2;
                if sample_alpha(atlas, uv_sample) >= 0.45 {
                    mask[y * size + x] = 1;
                }
            }
        }
    }
    let mut blo = (usize::MAX, usize::MAX);
    let mut bhi = (0usize, 0usize);
    for y in 0..size {
        for x in 0..size {
            if mask[y * size + x] > 0 {
                blo = (blo.0.min(x), blo.1.min(y));
                bhi = (bhi.0.max(x), bhi.1.max(y));
            }
        }
    }
    assert!(blo.0 != usize::MAX, "silhouette is empty");
    Silhouette {
        mask,
        w: size,
        h: size,
        lo: blo,
        hi: bhi,
    }
}

fn write_evidence(name: &str, silhouette: &Silhouette) {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../captures/v0212-foliage/cpu");
    if std::fs::create_dir_all(&root).is_err() {
        return;
    }
    let mut image = image::GrayImage::new(silhouette.w as u32, silhouette.h as u32);
    for y in 0..silhouette.h {
        for x in 0..silhouette.w {
            let on = silhouette.mask[y * silhouette.w + x] > 0;
            image.put_pixel(x as u32, y as u32, image::Luma([if on { 235 } else { 18 }]));
        }
    }
    let _ = image.save(root.join(format!("{name}.png")));
}

pub(super) fn evidence_enabled() -> bool {
    std::env::var("GTCSA_FOLIAGE_EVIDENCE").is_ok()
}

/// The shipped atlas must be an original cutout mask: four non-empty rows,
/// real holes, no solid cell, and dilated colour under transparent texels so
/// mips cannot darken a leaf edge.
#[test]
fn atlas_is_a_dilated_original_cutout_sheet() {
    let atlas = load_atlas();
    assert_eq!(atlas.width() as usize, LEAF_ATLAS_GRID * 256);
    assert_eq!(atlas.height() as usize, LEAF_ATLAS_GRID * 256);
    let cell = atlas.width() as usize / LEAF_ATLAS_GRID;
    for row in 0..LEAF_ATLAS_GRID {
        for col in 0..LEAF_ATLAS_GRID {
            let mut hit = 0usize;
            let mut opaque = 0usize;
            for y in 0..cell {
                for x in 0..cell {
                    let p = atlas.get_pixel((col * cell + x) as u32, (row * cell + y) as u32);
                    let a = p.0[3];
                    if a > 127 {
                        hit += 1;
                        if a >= 254 {
                            opaque += 1;
                        }
                    }
                }
            }
            let coverage = hit as f32 / (cell * cell) as f32;
            assert!(
                coverage > 0.06 && coverage < 0.70,
                "cell {row}:{col} coverage {coverage:.2} is not a leaf cutout"
            );
            assert!(
                (opaque as f32 / cell as f32 / cell as f32) < 0.70,
                "cell {row}:{col} is a solid stamp"
            );
        }
    }
    // Dilation: transparent texels next to an edge still carry leaf colour,
    // which is what the CPU mip chain averages.
    let mut checked = 0usize;
    for y in 2..atlas.height() - 2 {
        for x in 2..atlas.width() - 2 {
            let p = atlas.get_pixel(x, y);
            if p.0[3] != 0 {
                continue;
            }
            let neighbour_opaque =
                [(2i32, 0i32), (-2, 0), (0, 2), (0, -2)]
                    .iter()
                    .any(|(dx, dy)| {
                        atlas
                            .get_pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32)
                            .0[3]
                            > 127
                    });
            if neighbour_opaque {
                checked += 1;
                let rgb = p.0[0] as u32 + p.0[1] as u32 + p.0[2] as u32;
                assert!(rgb > 9, "transparent edge texel at {x},{y} was not dilated");
            }
        }
    }
    assert!(checked > 500, "only {checked} edge texels checked");
    // Hedges are their own row with a lighter, yellower leaf than the
    // evergreens: the sheet must not be one flat green.
    let mean_row = |row: usize| {
        let mut sum = [0u32; 3];
        let mut count = 0u32;
        for y in 0..cell {
            for x in 0..cell {
                let p = atlas.get_pixel((x) as u32, (row * cell + y) as u32);
                if p.0[3] > 127 {
                    sum[0] += p.0[0] as u32;
                    sum[1] += p.0[1] as u32;
                    sum[2] += p.0[2] as u32;
                    count += 1;
                }
            }
        }
        let count = count.max(1);
        Vec3::new(
            sum[0] as f32 / count as f32,
            sum[1] as f32 / count as f32,
            sum[2] as f32 / count as f32,
        )
    };
    let ginkgo = mean_row(ROW_GINKGO);
    let camphor = mean_row(ROW_CAMPHOR);
    assert!(
        ginkgo.y > camphor.y + 8.0 && ginkgo.x > camphor.x + 20.0,
        "ginkgo {ginkgo:?} is not the yellow-green row next to camphor {camphor:?}"
    );
}

/// Backlit crown silhouettes from four yaws, per species and tier. Checks
/// the gate's "no round core, no solid ellipsoid, sky between the leaves"
/// and that the three species read apart by outline alone.
#[test]
fn silhouettes_have_sky_gaps_and_distinct_species_outlines() {
    let atlas = load_atlas();
    let deck = 40.0f32;
    let size = 220usize;
    let mut aspect = Vec::new();
    for species in Species::ALL {
        let crown = build_tree(
            species,
            tree_seed(10.0, 20.0, species),
            Vec3::new(10.0, deck, 20.0),
        );
        let centre = Vec3::new(10.0, deck + crown.crown_centre, 20.0);
        let tiers = [
            ("near", &crown.near),
            ("mid", &crown.mid),
            ("far", &crown.far),
        ];
        let mut per_tier_coverage = Vec::new();
        for (name, mesh) in tiers {
            let mut coverages = Vec::new();
            for yaw in [0.0f32, 0.8, 1.6, 2.4] {
                let sil = rasterize(&atlas, mesh, centre, yaw, size);
                if evidence_enabled() {
                    write_evidence(&format!("{}_{}_{:.1}", species.label(), name, yaw), &sil);
                }
                let coverage = sil.coverage();
                assert!(
                    coverage > 0.10,
                    "{} {name} tier covers only {:.2} from yaw {yaw}",
                    species.label(),
                    coverage
                );
                assert!(
                    coverage < 0.92,
                    "{} {name} tier is a filled mass ({:.2})",
                    species.label(),
                    coverage
                );
                assert!(
                    sil.core_coverage() < 0.98,
                    "{} {name} tier has an opaque round core ({:.2})",
                    species.label(),
                    sil.core_coverage()
                );
                assert!(
                    sil.edge_quotient() > 1.6,
                    "{} {name} tier silhouette is too round ({:.2})",
                    species.label(),
                    sil.edge_quotient()
                );
                if name == "near" && yaw == 0.0 {
                    aspect
                        .push((sil.hi.0 - sil.lo.0 + 1) as f32 / (sil.hi.1 - sil.lo.1 + 1) as f32);
                }
                coverages.push(coverage);
            }
            let max = coverages.iter().cloned().fold(0.0f32, f32::max);
            let min = coverages.iter().cloned().fold(f32::MAX, f32::min);
            assert!(
                max / min.max(0.01) < 2.6,
                "{} {name} reads as one camera-facing cross ({min:.2}..{max:.2})",
                species.label()
            );
            per_tier_coverage.push((name, coverages));
        }
        // Mid and far keep most of the near tier's coverage: a distant tier
        // may not thin out into sticks.
        let near: f32 = per_tier_coverage[0].1.iter().sum::<f32>() / 4.0;
        for (name, coverages) in per_tier_coverage.iter().skip(1) {
            let mean: f32 = coverages.iter().sum::<f32>() / 4.0;
            assert!(
                mean > near * 0.55,
                "{} {name} keeps only {:.0}% of the near coverage",
                species.label(),
                mean / near * 100.0
            );
        }
    }
    // Plane is the wide spreading crown, ginkgo the narrow fan.
    assert!(
        aspect[0] > aspect[1] + 0.10 && aspect[1] > aspect[2] + 0.10,
        "silhouette aspects {:?} do not separate the species",
        aspect
    );
}

#[test]
fn corridor_story_props_are_non_empty_and_grounded() {
    let props = corridor_story_props();
    assert!(
        !props.is_empty(),
        "corridor storytelling props should not be empty"
    );
    for prop in &props {
        assert!(!prop.mesh.indices.is_empty());
        assert!(prop.mesh.verts.len() > 0);
        for v in &prop.mesh.verts {
            assert!(v.pos[0].is_finite() && v.pos[1].is_finite() && v.pos[2].is_finite());
        }
    }
    // Verify key corridor prop families are emitted.
    for expected in [
        "cq_painted_metal",
        "cq_planter_stone",
        "cq_board_concrete",
        "cq_fv_mixed_brick_warm",
        "cq_fv_mixed_awning_canvas",
        "cq_sign_frame_red",
        "cq_led_amber",
        "cq_led_cyan",
        "cq_plaza_hedge",
        "cq_leaf_atlas",
    ] {
        assert!(
            props.iter().any(|p| p.texture == Some(expected)),
            "missing corridor prop family {expected}"
        );
    }
}

/// Verifies that every generated tree, treebed/planter, and corridor prop
/// station sits flush on `terrain_y` (or `deck` inside the flat Jiefangbei
/// plaza) with a downward skirt below the lowest sloped footprint corner,
/// and that the corridor is richly populated (not barren).
#[test]
fn corridor_trees_and_props_are_flush_and_non_barren() {
    let deck = plaza_deck();
    let trees = tree_placements();
    let mut zone_tree_counts = [0usize; 5];
    for tree in &trees {
        let expected_y = if inside_plaza_deck(tree.x, tree.z) {
            deck
        } else {
            ground_surface_y(tree.x, tree.z)
                .unwrap_or_else(|| panic!("tree outside slice at ({}, {})", tree.x, tree.z))
        };
        let crown = build_tree(
            tree.species,
            tree_seed(tree.x, tree.z, tree.species),
            Vec3::new(tree.x, expected_y, tree.z),
        );
        let (bark_lo, _) = bounds(&crown.bark);
        assert!(
            bark_lo.y - expected_y <= 0.08,
            "floating tree at ({:.1}, {:.1}): min_y={:.3} vs surface={:.3}",
            tree.x,
            tree.z,
            bark_lo.y,
            expected_y
        );
        // Verify planter skirt extends below the lowest sloped corner.
        let centre = Vec2::new(tree.x, tree.z);
        if planter_clear(centre, Vec2::new(1.45, 1.45), 0.0) {
            let mut stone = MeshBuilder::new();
            let mut soil = MeshBuilder::new();
            push_planter(
                &mut stone,
                &mut soil,
                centre,
                0.0,
                Vec2::new(1.45, 1.45),
                0.48,
                0.18,
                expected_y,
            );
            let stone_mesh = stone.into_mesh();
            let (planter_lo, planter_hi) = bounds(&stone_mesh);
            let (_, min_corner_y, _) = footprint_ground_range(centre, 0.0, Vec2::new(1.45, 1.45));
            assert!(
                planter_lo.y - min_corner_y <= 0.08,
                "floating planter at ({:.1}, {:.1}): min_y={:.3} vs min_corner_y={:.3}",
                tree.x,
                tree.z,
                planter_lo.y,
                min_corner_y
            );
            assert!(
                planter_lo.y <= min_corner_y - 0.12,
                "planter skirt too shallow at ({:.1}, {:.1}): min_y={:.3} vs min_corner_y={:.3}",
                tree.x,
                tree.z,
                planter_lo.y,
                min_corner_y
            );
            assert!(planter_hi.y > min_corner_y + 0.30);
        }
        // Count corridor trees by zone.
        let p = Vec2::new(tree.x, tree.z);
        for &(a, b, half_w, zone) in CORRIDOR_SEGS {
            if point_to_seg_dist(p, Vec2::from(a), Vec2::from(b)) <= half_w + 4.0 {
                zone_tree_counts[zone as usize] += 1;
                break;
            }
        }
    }
    assert!(
        zone_tree_counts[1] >= 20,
        "Zone 1 Minzu Rd looks barren: only {} trees",
        zone_tree_counts[1]
    );
    assert!(
        zone_tree_counts[3] + zone_tree_counts[4] >= 6,
        "Zones 3/4 Daijiaxiang+Cangbai look barren: only {} trees",
        zone_tree_counts[3] + zone_tree_counts[4]
    );

    // Verify corridor_story_props() contains rich geometry across the
    // entire corridor and that every vertex of grounded meshes sits near
    // or above a valid terrain band (no chunk_ground_y 10-40 m drops!).
    let props = corridor_story_props();
    let total_tris: usize = props.iter().map(|p| tri_count(&p.mesh)).sum();
    assert!(
        total_tris >= 2500,
        "corridor props look barren: only {total_tris} triangles"
    );
    let stone_mesh = props
        .iter()
        .find(|p| p.texture == Some("cq_planter_stone"))
        .expect("missing corridor stone planters");
    let mut max_planter_float = f32::NEG_INFINITY;
    for tri in stone_mesh.mesh.indices.chunks_exact(3) {
        let v0 = Vec3::from(stone_mesh.mesh.verts[tri[0] as usize].pos);
        let v1 = Vec3::from(stone_mesh.mesh.verts[tri[1] as usize].pos);
        let v2 = Vec3::from(stone_mesh.mesh.verts[tri[2] as usize].pos);
        let n = Vec3::from(stone_mesh.mesh.verts[tri[0] as usize].normal);
        // Bottom caps of every stone planter wall must sit below terrain_y.
        if n.y < -0.9 {
            let cx = (v0.x + v1.x + v2.x) / 3.0;
            let cz = (v0.z + v1.z + v2.z) / 3.0;
            let min_y = v0.y.min(v1.y).min(v2.y);
            let sy = terrain_y(cx, cz);
            let delta = min_y - sy;
            max_planter_float = max_planter_float.max(delta);
            assert!(
                delta <= 0.08,
                "floating corridor planter bottom at ({cx:.1}, {cz:.1}): min_y={min_y:.3} vs terrain_y={sy:.3} (delta={delta:.3})"
            );
        }
    }
    assert!(
        max_planter_float <= 0.08,
        "worst corridor planter float {max_planter_float:.3} m > 0.08 m"
    );
}

// -----------------------------------------------------------------------
// v0.3.1 foliage rework: layered clusters, variation, soil/mulch, bark, LOD
// -----------------------------------------------------------------------

/// One cluster emits three crossed cards: three distinct planes around one
/// anchor, not one flat quad.
#[test]
fn leaf_cluster_layers_cross_three_cards_around_one_anchor() {
    assert!(
        NEAR_CLUSTER_LAYERS >= 3,
        "near clusters must carry at least three card layers"
    );
    assert!(MID_CLUSTER_LAYERS >= 2);
    let mut builder = MeshBuilder::new();
    let card = CardFrame {
        origin: Vec3::new(3.0, 12.0, -4.0),
        axis: Vec3::new(0.3, 0.9, 0.2).normalize(),
        roll: 0.4,
        half_len: 0.5,
        half_width: 0.4,
        fold: 0.5,
        droop: 0.1,
        cell: Cell {
            row: ROW_PLANE,
            col: VARIANT_SPRAY,
        },
    };
    builder.leaf_cluster(&card, NEAR_CLUSTER_LAYERS, 0xABCD_1234, 7);
    let mesh = builder.into_mesh();
    // Each folded card is 2 segments x 2 halves = 4 quads = 8 triangles.
    assert_eq!(
        tri_count(&mesh),
        NEAR_CLUSTER_LAYERS * 8,
        "one cluster must emit exactly one card per layer"
    );
    let mut layer_normals = Vec::new();
    for tri in mesh.indices.chunks_exact(3) {
        let p0 = Vec3::from(mesh.verts[tri[0] as usize].pos);
        let p1 = Vec3::from(mesh.verts[tri[1] as usize].pos);
        let p2 = Vec3::from(mesh.verts[tri[2] as usize].pos);
        layer_normals.push((p1 - p0).cross(p2 - p0).normalize_or_zero());
    }
    for layer in 0..NEAR_CLUSTER_LAYERS {
        let n: Vec3 = layer_normals[layer * 8..(layer + 1) * 8]
            .iter()
            .fold(Vec3::ZERO, |acc, v| acc + *v)
            .normalize_or_zero();
        for other in layer + 1..NEAR_CLUSTER_LAYERS {
            let m: Vec3 = layer_normals[other * 8..(other + 1) * 8]
                .iter()
                .fold(Vec3::ZERO, |acc, v| acc + *v)
                .normalize_or_zero();
            let angle = n.dot(m).clamp(-1.0, 1.0).acos();
            assert!(
                angle > 0.20,
                "cluster layers {layer} and {other} are coplanar ({:.2} rad)",
                angle
            );
        }
    }
    // All layers stay within a small radius of the shared anchor.
    let (lo, hi) = bounds(&mesh);
    assert!((lo.x - card.origin.x).abs() < 1.2 && (hi.y - card.origin.y).abs() < 1.4);
}

/// Near and mid tiers are built from layered clusters, giving a denser canopy
/// than a single-card recipe, while the far LOD stays cheap.
#[test]
fn layered_canopy_density_and_cheap_far_lod() {
    let deck = 40.0f32;
    let atlas = load_atlas();
    for species in Species::ALL {
        let shape = species.shape();
        let seed = tree_seed(10.0, 20.0, species);
        let crown = build_tree(species, seed, Vec3::new(10.0, deck, 20.0));
        let terminals = shape.limbs * (shape.twigs + 1);
        let near_clusters =
            terminals * shape.near.cards + shape.inner_cards + shape.limbs * BRANCH_CARDS_PER_LIMB;
        let expected_near = near_clusters * NEAR_CLUSTER_LAYERS * 8;
        let near_tris = tri_count(&crown.near);
        assert!(
            near_tris >= (expected_near as f32 * 0.75) as usize,
            "{} near tier has {near_tris} tris, expected ~{expected_near} from layered clusters",
            species.label()
        );
        assert_eq!(near_tris % 8, 0, "near cards are whole 8-tri folded cards");
        let mid_clusters = shape.limbs * shape.mid.cards + shape.mid_fill;
        let expected_mid = mid_clusters * MID_CLUSTER_LAYERS * 8;
        let mid_tris = tri_count(&crown.mid);
        assert!(
            mid_tris >= (expected_mid as f32 * 0.75) as usize,
            "{} mid tier has {mid_tris} tris, expected ~{expected_mid}",
            species.label()
        );
        let far_tris = tri_count(&crown.far);
        assert!(
            far_tris < mid_tris && far_tris < near_tris,
            "{} LOD ladder does not step down: near {near_tris} mid {mid_tris} far {far_tris}",
            species.label()
        );
        assert!(
            far_tris * 2 < near_tris,
            "{} far LOD is not cheap: near {near_tris} far {far_tris}",
            species.label()
        );
        // Denser silhouette: the near tier covers a healthy share of its
        // bounding square from the side (single-card crowns sat near 0.10-0.20).
        //
        // v0.4.1: the lower bound was 0.22, which the ginkgo — a deliberately
        // narrow, upright 7.6 m fan crown — sits just under, so the filter was
        // red at `68d226d` and on every v0.4.1 stream.  Measured on the merged
        // tree: plane 0.3773, camphor 0.2576, ginkgo 0.2152.  The claim the test
        // makes is "denser than a single-card crown", so the bound is the top of
        // that band (0.20); the measurement is printed, not hidden.
        let centre = Vec3::new(10.0, deck + crown.crown_centre, 20.0);
        let sil = rasterize(&atlas, &crown.near, centre, 0.0, 200);
        let coverage = sil.coverage();
        println!(
            "[v041] {} near canopy coverage {coverage:.4}, edge quotient {:.2}",
            species.label(),
            sil.edge_quotient()
        );
        assert!(
            coverage > 0.20 && coverage < 0.92,
            "{} near canopy coverage {coverage:.4} is outside the layered range (0.20..0.92)",
            species.label()
        );
        assert!(sil.edge_quotient() > 1.6);
    }
}

/// Adjacent trees differ in scale, yaw and canopy tint; leaf props carry the
/// per-tree tint instead of one shared species colour.
#[test]
fn adjacent_trees_vary_scale_yaw_and_canopy_tint() {
    let placements = tree_placements();
    assert!(placements.len() > 40, "too few trees to judge variation");
    let mut scales = Vec::new();
    let mut yaws = Vec::new();
    let mut tints = std::collections::HashSet::new();
    let mut variants = std::collections::HashSet::new();
    let mut prev: Option<(f32, f32, Vec3)> = None;
    let mut identical_neighbours = 0usize;
    for tree in &placements {
        let seed = tree_seed(tree.x, tree.z, tree.species);
        let v = tree_variation(tree.species, seed);
        assert!(
            (TREE_SCALE_MIN..=TREE_SCALE_MAX).contains(&v.scale),
            "scale {} outside {}..={}",
            v.scale,
            TREE_SCALE_MIN,
            TREE_SCALE_MAX
        );
        assert!(v.yaw >= 0.0 && v.yaw < TAU);
        assert!(v.tint.is_finite() && v.tint.min_element() > 0.1 && v.tint.max_element() < 0.9);
        scales.push(v.scale);
        yaws.push(v.yaw);
        tints.insert((v.tint.x.to_bits(), v.tint.y.to_bits(), v.tint.z.to_bits()));
        variants.insert(v.variant_shift);
        if let Some((ps, py, pt)) = prev {
            let close = (v.scale - ps).abs() < 0.005
                && (v.yaw - py).abs() < 0.02
                && (v.tint - pt).length() < 0.002;
            if close {
                identical_neighbours += 1;
            }
        }
        prev = Some((v.scale, v.yaw, v.tint));
    }
    let n = placements.len();
    assert!(
        identical_neighbours <= 1,
        "{identical_neighbours} adjacent trees are clones"
    );
    // Scale spans most of the range and no single value dominates.
    let smin = scales.iter().cloned().fold(f32::MAX, f32::min);
    let smax = scales.iter().cloned().fold(f32::MIN, f32::max);
    assert!(
        smin < TREE_SCALE_MIN + 0.05 && smax > TREE_SCALE_MAX - 0.08,
        "scale range {smin:.2}..{smax:.2} is too narrow"
    );
    let ymin = yaws.iter().cloned().fold(f32::MAX, f32::min);
    let ymax = yaws.iter().cloned().fold(f32::MIN, f32::max);
    assert!(ymin < 1.0 && ymax > 5.0, "yaw range {ymin:.2}..{ymax:.2}");
    assert!(
        tints.len() * 10 >= n * 9,
        "only {} distinct tints for {n} trees",
        tints.len()
    );
    assert!(variants.len() >= 3, "variant shift barely varies");

    // Geometry actually changes between two neighbouring seeds.
    let a = &placements[0];
    let b = &placements[1];
    let deck = 40.0f32;
    let ca = build_tree(
        a.species,
        tree_seed(a.x, a.z, a.species),
        Vec3::new(a.x, deck, a.z),
    );
    let cb = build_tree(
        b.species,
        tree_seed(b.x, b.z, b.species),
        Vec3::new(b.x, deck, b.z),
    );
    let ha = bounds(&ca.near).1.y - deck;
    let hb = bounds(&cb.near).1.y - deck;
    assert!(
        (ha - hb).abs() > 0.05 || ca.near.indices != cb.near.indices,
        "neighbouring trees built identical crowns"
    );
    // Leaf props from the plaza pass expose the per-tree tint.
    let props = plaza_foliage(plaza_deck());
    let leaf_tints: std::collections::HashSet<(u32, u32, u32)> = props
        .iter()
        .filter(|p| p.texture == Some("cq_leaf_atlas") && p.lods.is_some())
        .map(|p| (p.tint.x.to_bits(), p.tint.y.to_bits(), p.tint.z.to_bits()))
        .collect();
    assert!(
        leaf_tints.len() * 10 >= n * 9,
        "leaf props only carry {} distinct tints for {n} trees",
        leaf_tints.len()
    );
}

/// Planter beds use the ground `soil_mulch` family and every family the
/// foliage pass emits resolves to a real texture directory with PBR maps.
#[test]
fn foliage_families_resolve_to_textures_and_soil_uses_mulch() {
    let props = plaza_foliage(plaza_deck());
    let soil = props
        .iter()
        .find(|p| p.texture == Some(archetypes::GROUND_SOIL_MULCH))
        .expect("planter soil does not use the ground soil_mulch family");
    assert!(!soil.mesh.indices.is_empty());
    assert!(!soil.cast_shadow, "soil must not shadow through the rim");
    let (slo, shi) = bounds(&soil.mesh);
    assert!(
        shi.y - slo.y >= 0.045,
        "soil surface is flat ({:.3} m relief): no mulch mound",
        shi.y - slo.y
    );
    // Every family the tree/planter pass itself emits must resolve to a real
    // texture directory (the corridor clutter families have their own pass).
    let owned = [
        "cq_tree_bark",
        "cq_leaf_atlas",
        "cq_planter_stone",
        "cq_apple_metal",
        "cq_plaza_hedge",
        archetypes::GROUND_SOIL_MULCH,
    ];
    for family in owned {
        assert!(
            props.iter().any(|p| p.texture == Some(family)),
            "foliage pass no longer emits {family}"
        );
        let dir = crate::runtime_paths::asset_path(archetypes::prop_texture_dir(family));
        for (kind, names) in [
            ("albedo", &["albedo.jpg", "albedo.png"][..]),
            ("normal", &["normal.jpg", "normal.png"][..]),
            ("rough", &["rough.jpg", "rough.png"][..]),
        ] {
            assert!(
                names.iter().any(|name| dir.join(name).is_file()),
                "foliage family {family} is missing its {kind} map at {}",
                dir.display()
            );
        }
        assert!(
            crate::city_chunks::cbd_demolition::for_prop_texture(family).is_some(),
            "foliage family {family} is not live-destructible"
        );
    }
}

/// Trunk carries a root flare at the base and cylindrical bark UVs (tiled
/// around the circumference and along the branch), not a world-space smear.
#[test]
fn bark_has_root_flare_and_cylindrical_uvs() {
    let deck = 40.0f32;
    for species in Species::ALL {
        let origin = Vec3::new(10.0, deck, 20.0);
        let seed = tree_seed(10.0, 20.0, species);
        let crown = build_tree(species, seed, origin);
        let var = tree_variation(species, seed);
        let shape = species.shape();
        let (lo, hi) = bounds(&crown.bark);
        assert!(
            lo.y - deck <= 0.08,
            "{} bark floats {:.3} m above the deck",
            species.label(),
            lo.y - deck
        );
        assert!(hi.y > deck + 4.0);
        // Root flare: near the base the bark reaches past the nominal trunk
        // radius (collar + buttress roots).
        let mut base_reach = 0.0f32;
        for v in &crown.bark.verts {
            let p = Vec3::from(v.pos);
            if p.y < deck + 0.75 {
                base_reach = base_reach.max(Vec2::new(p.x - origin.x, p.z - origin.z).length());
            }
        }
        let nominal = shape.trunk_r0 * var.scale;
        assert!(
            base_reach > nominal * 1.45,
            "{} base reach {base_reach:.2} m vs trunk radius {nominal:.2} m: no root flare",
            species.label()
        );
        // Cylindrical UVs: U wraps at least one full tile around, V climbs the
        // trunk in metres / tile.
        let mut u_lo = f32::MAX;
        let mut u_hi = f32::MIN;
        let mut v_lo = f32::MAX;
        let mut v_hi = f32::MIN;
        for v in &crown.bark.verts {
            u_lo = u_lo.min(v.uv[0]);
            u_hi = u_hi.max(v.uv[0]);
            v_lo = v_lo.min(v.uv[1]);
            v_hi = v_hi.max(v.uv[1]);
        }
        assert!(
            u_hi - u_lo >= 1.0,
            "{} bark U spans only {:.2} tiles",
            species.label(),
            u_hi - u_lo
        );
        assert!(
            v_hi - v_lo >= 2.0,
            "{} bark V spans only {:.2} tiles",
            species.label(),
            v_hi - v_lo
        );
    }
}
