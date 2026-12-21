//! Three-tier mesh LOD registry and a CPU vertex-clustering decimator.
//!
//! The renderer keeps the LOD metadata **outside** `DrawCmd`: `DrawCmd` stays a
//! plain "draw this mesh with this material at this transform" record, and LOD
//! groups are looked up by `mesh_id` in [`LodRegistry`]. That keeps every
//! gameplay call site untouched while still letting a chunk batch switch to its
//! combined HLOD mesh at [`CHUNK_HLOD_DIST`].
//!
//! Imported GLB props and building chunks that ship no explicit `lod1`/`lod2`
//! scenes get them generated at load time by [`simplify_cpu_mesh`].

use engine_core::Aabb;
use glam::Vec3;

use crate::culling::{
    BUILDING_MAX_DIST, CHUNK_HLOD_DIST, MEDIUM_PROP_MAX_DIST, MEDIUM_PROP_SHADOW_DIST,
};
use crate::mesh::{CpuMesh, Vertex};

/// Edge length of one city chunk in metres (Workstream C's `10 x 6` downtown).
pub const CHUNK_SIZE_M: f32 = 128.0;

/// Props switch from `lod0` to `lod1` at this camera distance.
pub const PROP_LOD1_DIST: f32 = 40.0;
/// Props switch from `lod1` to `lod2` at this camera distance.
pub const PROP_LOD2_DIST: f32 = 110.0;
/// Buildings switch from `lod0` to `lod1` at this camera distance.
pub const BUILDING_LOD1_DIST: f32 = 60.0;

/// Vertex-cluster grid used for the generated `lod1` (~35% triangles).
pub const LOD1_DIVISIONS: u32 = 24;
/// Vertex-cluster grid used for the generated `lod2` (~12% triangles).
pub const LOD2_DIVISIONS: u32 = 10;

/// Mesh below this vertex count is left alone: clustering a 96-vertex prop
/// removes more silhouette than it saves.
const MIN_SIMPLIFY_VERTS: usize = 96;

/// One mesh's LOD ladder.
#[derive(Clone, Copy, Debug)]
pub struct LodGroup {
    /// `0..d1` metres, 100% triangles.
    pub lod0: usize,
    /// `d1..d2` metres, ~35% triangles.
    pub lod1: usize,
    /// `> d2` metres, ~12% triangles or the combined chunk HLOD box proxy.
    pub lod2: usize,
    /// `true` when `lod2` is a shared chunk HLOD mesh, which lets the renderer
    /// de-duplicate the chunk's facade batches at [`CHUNK_HLOD_DIST`].
    pub lod2_is_hlod: bool,
    pub d1: f32,
    pub d2: f32,
    /// Hard cull distance in metres.
    pub max_dist: f32,
    pub local_aabb: Aabb,
}

impl LodGroup {
    /// Prop ladder: `40 m` / `110 m` / cull at the medium-prop budget.
    pub fn prop(lod0: usize, lod1: usize, lod2: usize, local_aabb: Aabb) -> Self {
        Self {
            lod0,
            lod1,
            lod2,
            lod2_is_hlod: false,
            d1: PROP_LOD1_DIST,
            d2: PROP_LOD2_DIST,
            max_dist: MEDIUM_PROP_MAX_DIST,
            local_aabb,
        }
    }

    /// Building ladder: LOD1 at `60 m`, then the combined chunk HLOD at `220 m`.
    pub fn chunk(lod0: usize, lod1: usize, hlod: usize, local_aabb: Aabb) -> Self {
        Self {
            lod0,
            lod1,
            lod2: hlod,
            lod2_is_hlod: true,
            d1: BUILDING_LOD1_DIST,
            d2: CHUNK_HLOD_DIST,
            max_dist: BUILDING_MAX_DIST,
            local_aabb,
        }
    }

    /// Mesh to draw for a camera position, or `None` when the draw is culled.
    #[inline]
    pub fn select(&self, cam_pos: Vec3, world_center: Vec3, lod_bias: f32) -> Option<usize> {
        self.select_level(cam_pos.distance(world_center), lod_bias)
            .map(|(mesh_id, _)| mesh_id)
    }

    /// Distance-driven selection returning the mesh id and its LOD level.
    #[inline]
    pub fn select_level(&self, distance: f32, lod_bias: f32) -> Option<(usize, u8)> {
        let bias = if lod_bias.is_finite() && lod_bias > 0.0 {
            lod_bias
        } else {
            1.0
        };
        if distance > self.max_dist * bias {
            return None;
        }
        if distance < self.d1 * bias {
            Some((self.lod0, 0))
        } else if distance < self.d2 * bias {
            Some((self.lod1, 1))
        } else {
            Some((self.lod2, 2))
        }
    }

    /// Hysteretic variant of [`Self::select_level`].
    ///
    /// `last` is the tier this mesh was drawn with on the previous frame. A
    /// tier change only happens once the distance clears the threshold by
    /// `hysteresis` (a fraction of it), so a camera that sits exactly on the
    /// switch distance cannot alternate between two different meshes.
    #[inline]
    pub fn select_level_sticky(
        &self,
        distance: f32,
        lod_bias: f32,
        last: u8,
        hysteresis: f32,
    ) -> Option<(usize, u8)> {
        let bias = if lod_bias.is_finite() && lod_bias > 0.0 {
            lod_bias
        } else {
            1.0
        };
        if distance > self.max_dist * bias {
            return None;
        }
        let h = hysteresis.clamp(0.0, 0.4);
        if h <= 0.0 {
            return self.select_level(distance, lod_bias);
        }
        let d1 = self.d1 * bias;
        let d2 = self.d2 * bias;
        let level = match last {
            0 => {
                if distance > d2 * (1.0 + h) {
                    2
                } else if distance > d1 * (1.0 + h) {
                    1
                } else {
                    0
                }
            }
            1 => {
                if distance < d1 * (1.0 - h) {
                    0
                } else if distance > d2 * (1.0 + h) {
                    2
                } else {
                    1
                }
            }
            _ => {
                if distance < d1 * (1.0 - h) {
                    0
                } else if distance < d2 * (1.0 - h) {
                    1
                } else {
                    2
                }
            }
        };
        let mesh_id = match level {
            0 => self.lod0,
            1 => self.lod1,
            _ => self.lod2,
        };
        Some((mesh_id, level))
    }

    /// Distances at which each tier switches, for `--stats`-style reporting.
    pub fn tier_distances(&self, lod_bias: f32) -> [f32; 3] {
        let bias = if lod_bias.is_finite() && lod_bias > 0.0 {
            lod_bias
        } else {
            1.0
        };
        [self.d1 * bias, self.d2 * bias, self.max_dist * bias]
    }

    /// Smallest distance at which the draw casts shadows (props only).
    pub fn cast_shadow_within(&self) -> f32 {
        if self.lod2_is_hlod {
            f32::INFINITY
        } else {
            MEDIUM_PROP_SHADOW_DIST
        }
    }
}

/// Resolved LOD for one draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedLod {
    pub mesh_id: usize,
    pub level: u8,
    pub hlod: bool,
}

/// `mesh_id -> LodGroup` map, kept dense so the per-frame lookup is one indexed
/// load instead of a hash probe.
#[derive(Default)]
pub struct LodRegistry {
    groups: Vec<Option<LodGroup>>,
    /// Opt-in hysteresis half-width per group, as a fraction of `d1`/`d2`
    /// (v0.2.12 leaf tiers). `0.0` keeps the legacy stateless thresholds.
    hysteresis: Vec<f32>,
    /// Last resolved tier per group; only read for groups with hysteresis.
    last_tier: std::cell::RefCell<Vec<u8>>,
}

impl LodRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers (or replaces) the ladder for `mesh_id`.
    pub fn set(&mut self, mesh_id: usize, group: LodGroup) {
        if self.groups.len() <= mesh_id {
            self.groups.resize(mesh_id + 1, None);
            self.hysteresis.resize(mesh_id + 1, 0.0);
            self.last_tier.borrow_mut().resize(mesh_id + 1, 0);
        }
        self.groups[mesh_id] = Some(group);
        self.hysteresis[mesh_id] = 0.0;
        self.last_tier.borrow_mut()[mesh_id] = 0;
    }

    /// Makes a group's tier switches sticky: a tier only changes once the
    /// distance clears the neighbouring threshold by `fraction` of it, so a
    /// camera hovering on the boundary cannot flip tier every frame. The leaf
    /// tiers use this because their near/mid/far meshes look different.
    pub fn set_hysteresis(&mut self, mesh_id: usize, fraction: f32) {
        if self.groups.len() <= mesh_id {
            self.groups.resize(mesh_id + 1, None);
            self.hysteresis.resize(mesh_id + 1, 0.0);
            self.last_tier.borrow_mut().resize(mesh_id + 1, 0);
        }
        self.hysteresis[mesh_id] = fraction.clamp(0.0, 0.4);
    }

    pub fn hysteresis(&self, mesh_id: usize) -> f32 {
        self.hysteresis.get(mesh_id).copied().unwrap_or(0.0)
    }

    pub fn get(&self, mesh_id: usize) -> Option<&LodGroup> {
        self.groups.get(mesh_id).and_then(|g| g.as_ref())
    }

    pub fn remove(&mut self, mesh_id: usize) {
        if let Some(slot) = self.groups.get_mut(mesh_id) {
            *slot = None;
        }
        if let Some(slot) = self.hysteresis.get_mut(mesh_id) {
            *slot = 0.0;
        }
    }

    pub fn len(&self) -> usize {
        self.groups.iter().filter(|g| g.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(|g| g.is_none())
    }

    /// Resolves the mesh a draw should submit at `distance`. Unregistered meshes
    /// pass through unchanged as LOD0.
    #[inline]
    pub fn resolve(&self, mesh_id: usize, distance: f32, lod_bias: f32) -> Option<ResolvedLod> {
        let Some(group) = self.get(mesh_id) else {
            return Some(ResolvedLod {
                mesh_id,
                level: 0,
                hlod: false,
            });
        };
        let hysteresis = self.hysteresis(mesh_id);
        let (mesh_id, level) = if hysteresis > 0.0 {
            let mut tiers = self.last_tier.borrow_mut();
            let last = tiers.get(mesh_id).copied().unwrap_or(0);
            let (id, level) = group.select_level_sticky(distance, lod_bias, last, hysteresis)?;
            if let Some(slot) = tiers.get_mut(mesh_id) {
                *slot = level;
            }
            (id, level)
        } else {
            group.select_level(distance, lod_bias)?
        };
        Some(ResolvedLod {
            mesh_id,
            level,
            hlod: group.lod2_is_hlod && level == 2,
        })
    }
}

/// Fast vertex-clustering decimator.
///
/// Vertices are quantised into a `divisions^3` grid *plus the normal octant*, so
/// a corner shared by two differently-oriented faces never averages into a
/// smeared normal, and a UV seam (which duplicates positions) collapses instead
/// of stretching. Triangles that degenerate after clustering are dropped.
pub fn simplify_cpu_mesh(src: &CpuMesh, divisions: u32) -> CpuMesh {
    if src.verts.len() < MIN_SIMPLIFY_VERTS || divisions < 4 {
        return src.clone();
    }
    let (mut bmin, mut bmax) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for v in &src.verts {
        let p = Vec3::from(v.pos);
        bmin = bmin.min(p);
        bmax = bmax.max(p);
    }
    let cell = ((bmax - bmin) / divisions as f32).max(Vec3::splat(1e-3));
    let mut cell_to_new: std::collections::HashMap<[i32; 4], u32> =
        std::collections::HashMap::new();
    let mut remap = vec![0u32; src.verts.len()];
    let mut out_verts: Vec<Vertex> = Vec::new();

    for (idx, v) in src.verts.iter().enumerate() {
        let p = Vec3::from(v.pos);
        // Normal octant keeps hard edges crisp across clustered cells.
        let n_oct = ((v.normal[0] > 0.0) as i32)
            | (((v.normal[1] > 0.0) as i32) << 1)
            | (((v.normal[2] > 0.0) as i32) << 2);
        let key = [
            ((p.x - bmin.x) / cell.x).floor() as i32,
            ((p.y - bmin.y) / cell.y).floor() as i32,
            ((p.z - bmin.z) / cell.z).floor() as i32,
            n_oct,
        ];
        let new_idx = *cell_to_new.entry(key).or_insert_with(|| {
            let id = out_verts.len() as u32;
            out_verts.push(*v);
            id
        });
        remap[idx] = new_idx;
    }

    let mut out_indices: Vec<u32> = Vec::with_capacity(src.indices.len() / 2);
    for tri in src.indices.chunks_exact(3) {
        let (a, b, c) = (
            remap[tri[0] as usize],
            remap[tri[1] as usize],
            remap[tri[2] as usize],
        );
        if a != b && b != c && a != c {
            out_indices.extend_from_slice(&[a, b, c]);
        }
    }

    if out_verts.is_empty() || out_indices.is_empty() {
        return src.clone();
    }
    CpuMesh {
        verts: out_verts,
        indices: out_indices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::GpuMesh;
    use glam::Vec2;

    fn tri_count(m: &CpuMesh) -> usize {
        m.indices.len() / 3
    }

    fn bounds(m: &CpuMesh) -> (Vec3, Vec3) {
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for v in &m.verts {
            let p = Vec3::from(v.pos);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        (lo, hi)
    }

    #[test]
    fn simplify_keeps_tiny_meshes_untouched() {
        let box_mesh = GpuMesh::unit_box_cpu(Vec2::ONE);
        let out = simplify_cpu_mesh(&box_mesh, LOD1_DIVISIONS);
        assert_eq!(out.verts.len(), box_mesh.verts.len());
        assert_eq!(out.indices.len(), box_mesh.indices.len());
        // Sub-96-vertex input is intentionally copied even at a coarse grid.
        assert!(simplify_cpu_mesh(&box_mesh, 2).indices.len() == box_mesh.indices.len());
    }

    #[test]
    fn simplify_clusters_dense_building_geometry() {
        let dense = GpuMesh::subdivided_box_cpu(Vec2::splat(4.0), [24, 40, 24]);
        let lod1 = simplify_cpu_mesh(&dense, LOD1_DIVISIONS);
        let lod2 = simplify_cpu_mesh(&dense, LOD2_DIVISIONS);

        assert!(lod1.verts.len() < dense.verts.len());
        assert!(lod2.verts.len() < lod1.verts.len());
        assert!(tri_count(&lod1) < tri_count(&dense));
        assert!(tri_count(&lod2) < tri_count(&lod1));
        // The coarse tier of a box shell keeps only cell-boundary triangles.
        assert!(
            tri_count(&lod2) * 100 < tri_count(&dense) * 35,
            "lod2 {} tris vs dense {}",
            tri_count(&lod2),
            tri_count(&dense)
        );
        // Silhouette must stay put: clustering never moves vertices outside the
        // source bounds.
        let (dlo, dhi) = bounds(&dense);
        let (llo, lhi) = bounds(&lod2);
        assert!((dlo - llo).abs().max_element() < 1e-3);
        assert!((dhi - lhi).abs().max_element() < 1e-3);
        // No degenerate triangles survive.
        for tri in lod2.indices.chunks_exact(3) {
            assert!(tri[0] != tri[1] && tri[1] != tri[2] && tri[0] != tri[2]);
        }
    }

    #[test]
    fn lod_group_selects_three_tiers_and_culls() {
        let group = LodGroup::prop(10, 11, 12, Aabb::from_center_half(Vec3::ZERO, Vec3::ONE));
        let center = Vec3::ZERO;
        // d1 = 40 m, d2 = 110 m, max = 260 m at bias 1.0.
        assert_eq!(
            group.select(Vec3::new(0.0, 0.0, 39.0), center, 1.0),
            Some(10)
        );
        assert_eq!(
            group.select(Vec3::new(0.0, 0.0, 41.0), center, 1.0),
            Some(11)
        );
        assert_eq!(
            group.select(Vec3::new(0.0, 0.0, 111.0), center, 1.0),
            Some(12)
        );
        assert_eq!(group.select(Vec3::new(0.0, 0.0, 261.0), center, 1.0), None);
        // Standard bias 1.0 keeps the tuned distances.
        assert_eq!(group.tier_distances(1.0), [40.0, 110.0, 260.0]);
        // Ultra 1.35 pushes every switch outward.
        assert_eq!(
            group.select(Vec3::new(0.0, 0.0, 45.0), center, 1.35),
            Some(10)
        );
        assert_eq!(
            group.select(Vec3::new(0.0, 0.0, 300.0), center, 1.35),
            Some(12)
        );
    }

    #[test]
    fn chunk_group_switches_to_hlod_at_two_hundred_twenty_metres() {
        let group = LodGroup::chunk(
            20,
            21,
            22,
            Aabb::from_center_half(Vec3::ZERO, Vec3::splat(64.0)),
        );
        assert_eq!(group.d2, CHUNK_HLOD_DIST);
        assert_eq!(
            group.select(Vec3::new(0.0, 0.0, 219.0), Vec3::ZERO, 1.0),
            Some(21)
        );
        assert_eq!(
            group.select(Vec3::new(0.0, 0.0, 221.0), Vec3::ZERO, 1.0),
            Some(22)
        );
        assert_eq!(group.cast_shadow_within(), f32::INFINITY);
    }

    #[test]
    fn registry_passes_unregistered_meshes_through_as_lod0() {
        let mut lods = LodRegistry::new();
        lods.set(
            4,
            LodGroup::prop(4, 5, 6, Aabb::from_center_half(Vec3::ZERO, Vec3::ONE)),
        );
        assert_eq!(lods.len(), 1);
        assert!(!lods.is_empty());

        let unknown = lods.resolve(99, 1000.0, 1.0).unwrap();
        assert_eq!(
            unknown,
            ResolvedLod {
                mesh_id: 99,
                level: 0,
                hlod: false
            }
        );

        let near = lods.resolve(4, 10.0, 1.0).unwrap();
        assert_eq!((near.mesh_id, near.level), (4, 0));
        let far = lods.resolve(4, 150.0, 1.0).unwrap();
        assert_eq!((far.mesh_id, far.level, far.hlod), (6, 2, false));
        assert!(lods.resolve(4, 500.0, 1.0).is_none());

        lods.remove(4);
        assert!(lods.is_empty());
    }

    #[test]
    fn chunk_lod_reports_hlod_flag_only_for_the_hlod_tier() {
        let mut lods = LodRegistry::new();
        lods.set(
            7,
            LodGroup::chunk(7, 8, 9, Aabb::from_center_half(Vec3::ZERO, Vec3::ONE)),
        );
        assert!(!lods.resolve(7, 100.0, 1.0).unwrap().hlod);
        assert!(lods.resolve(7, 400.0, 1.0).unwrap().hlod);
    }

    /// v0.2.12 leaf tiers: a camera hovering on a switch distance must not flip
    /// tier every frame. Without hysteresis the same sweep flips on every step
    /// that crosses the threshold; with it, a single crossing holds.
    #[test]
    fn leaf_hysteresis_stops_tier_flapping_on_the_boundary() {
        let group = LodGroup {
            lod0: 10,
            lod1: 11,
            lod2: 12,
            d1: 24.0,
            d2: 54.0,
            max_dist: 140.0,
            lod2_is_hlod: false,
            local_aabb: Aabb::from_center_half(Vec3::ZERO, Vec3::splat(5.0)),
        };
        let sweep = |hysteresis: f32| {
            let mut lods = LodRegistry::new();
            lods.set(10, group);
            if hysteresis > 0.0 {
                lods.set_hysteresis(10, hysteresis);
            }
            let mut flips = 0usize;
            let mut last = 0u8;
            // A viewer walking out and creeping back across the 24 m switch.
            for step in 0..200 {
                let d = 24.0 + ((step as f32) * 0.55).sin() * 0.45;
                let resolved = lods.resolve(10, d, 1.0).unwrap();
                if resolved.level != last {
                    flips += 1;
                    last = resolved.level;
                }
            }
            flips
        };
        assert!(sweep(0.0) >= 3, "the stateless ladder should flap");
        assert_eq!(sweep(0.14), 0, "hysteresis must hold the tier");
        // ...but a real move still switches, and the far tier still culls.
        let mut lods = LodRegistry::new();
        lods.set(10, group);
        lods.set_hysteresis(10, 0.14);
        assert_eq!(lods.resolve(10, 10.0, 1.0).unwrap().level, 0);
        assert_eq!(lods.resolve(10, 30.0, 1.0).unwrap().level, 1);
        // Outward the tier only changes past d2 * (1 + 0.14): 54 -> 61.6 m.
        assert_eq!(lods.resolve(10, 58.0, 1.0).unwrap().level, 1);
        assert_eq!(lods.resolve(10, 70.0, 1.0).unwrap().level, 2);
        // Walking back in, the group leaves mid only below d1 * (1 - 0.14).
        assert_eq!(lods.resolve(10, 50.0, 1.0).unwrap().level, 2);
        assert_eq!(lods.resolve(10, 40.0, 1.0).unwrap().level, 1);
        assert_eq!(lods.resolve(10, 22.0, 1.0).unwrap().level, 1);
        assert_eq!(lods.resolve(10, 19.0, 1.0).unwrap().level, 0);
        assert!(lods.resolve(10, 200.0, 1.0).is_none());
        assert_eq!(lods.hysteresis(10), 0.14);
    }
}
