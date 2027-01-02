use super::*;

#[test]
fn document_matches_the_plan_frame() {
    let frame = frame();
    assert_eq!(frame.chunks.len(), 141, "141 expansion cells");
    assert_eq!(frame.gates.len(), 17);
    assert_eq!(frame.counts.gates_open, 9);
    assert_eq!(frame.counts.gates_closed, 8);
    assert_eq!(frame.water.len(), 2);
    // The shipped window must never be claimed by the extension document.
    for chunk in &frame.chunks {
        assert!(
            chunk.cx < 0 || chunk.cx > 5 || chunk.cz < 0 || chunk.cz > 6,
            "cell {} x {} belongs to the shipped slice",
            chunk.cx,
            chunk.cz
        );
    }
}

#[test]
fn ring_meshes_the_planned_circuit() {
    let frame = frame();
    let length = ring_length();
    assert!(
        (length - frame.wall.length_m).abs() < 8.0,
        "meshed length {length} vs plan {}",
        frame.wall.length_m
    );
    assert!(stations().len() > 3000, "2 m station spacing");
}

#[test]
fn wall_runs_leave_a_hole_at_every_gate() {
    let frame = frame();
    let stations_ref = stations();
    let colliders = wall_colliders();
    assert!(!colliders.is_empty());
    for gate in &frame.gates {
        let station = station_of(stations_ref, Vec2::from(gate.pos));
        let half = opening_half(gate);
        // No wall collider may cover the middle of an opening.
        for collider in colliders {
            let dx = collider.center.x - gate.pos[0];
            let dz = collider.center.z - gate.pos[1];
            let along = dx * (-collider.yaw.sin()) + dz * collider.yaw.cos();
            let across = dx * collider.yaw.cos() + dz * collider.yaw.sin();
            let in_opening = along.abs() < half - 0.5 && across.abs() < collider.half.z + 0.4;
            assert!(
                !in_opening,
                "{} is blocked by a wall collider ({} m from the opening axis)",
                gate.name_en, along
            );
        }
        assert!(station.is_finite());
    }
    // The gatehouse bearing must follow the wall at that gate, not the
    // circuit's first station (the v0.2.9 first cut had exactly that bug).
    for gate in &frame.gates {
        let station = station_of(stations_ref, Vec2::from(gate.pos));
        let tangent = end_tangent(
            stations_ref,
            Station {
                p: Vec2::from(gate.pos),
                s: station,
                y: 0.0,
            },
            true,
        );
        let sample = stations_ref
            .iter()
            .min_by(|a, b| {
                (a.s - station)
                    .abs()
                    .partial_cmp(&(b.s - station).abs())
                    .unwrap()
            })
            .expect("station");
        let ring = if let Some(next) = stations_ref.iter().find(|s| s.s > sample.s + 0.5) {
            next.p - sample.p
        } else {
            sample.p - stations_ref[0].p
        };
        let ring = ring.normalize_or_zero();
        assert!(
            tangent.dot(ring) > 0.96,
            "{} gatehouse bearing {tangent:?} is off the wall {ring:?}",
            gate.name_en
        );
    }

    // Nine open gates must not carry a door; eight closed gates must.
    assert_eq!(gate_doors().len(), 8);
    for door in gate_doors() {
        let gate = frame
            .gates
            .iter()
            .find(|gate| gate.name_zh == door.gate)
            .expect("door names its gate");
        assert!(!gate.open(), "an open gate must not get a door");
    }
}

#[test]
fn wall_section_is_thick_and_battered() {
    let frame = frame();
    let gate = &frame.gates[7];
    let station = station_of(stations(), Vec2::from(gate.pos));
    let target = (station + 40.0) % ring_length();
    let sample = stations()
        .iter()
        .find(|s| (s.s - target).abs() < 1.5)
        .copied()
        .expect("station at target");
    let tangent = end_tangent(stations(), sample, true);
    let normal = Vec2::new(-tangent.y, tangent.x);
    let mut base = 0.0f32;
    let mut top = 0.0f32;
    let mut found = 0usize;
    for run in wall_runs() {
        for v in &run.mesh.verts {
            let p = Vec2::new(v.pos[0], v.pos[2]);
            if p.distance(sample.p) < 7.0 {
                found += 1;
                let lateral = (p - sample.p).dot(normal).abs();
                let height = v.pos[1] - sample.y;
                if height < 0.0 {
                    base = base.max(lateral);
                }
                if height > frame.wall.section.height_m - 0.3 {
                    top = top.max(lateral);
                }
            }
        }
    }
    assert!(found > 0, "no wall geometry at the sample station");
    let base_half = frame.wall.section.base_thickness_m * 0.5;
    let top_half = frame.wall.section.top_thickness_m * 0.5;
    assert!(
        (base - base_half).abs() < 0.5,
        "base half {base} vs {base_half}"
    );
    assert!(
        (top - (top_half + frame.wall.section.coping_overhang_m)).abs() < 0.5,
        "top half {top} vs {top_half} + overhang"
    );
    assert!(base > top, "the wall must batter inwards ({base} vs {top})");
}

#[test]
fn every_extension_cell_is_budgeted_once() {
    let budget = budget();
    assert_eq!(budget.chunks.len(), 183);
    let shipped = budget.chunks.iter().filter(|row| row.shipped).count();
    assert_eq!(shipped, 42);
    assert_eq!(budget.chunks.len() - shipped, 141);
    assert!(budget.wall_tris > 20_000);
    assert!(budget.wall_hlod_tris > 0);
    assert!(budget.wall_hlod_tris < budget.wall_tris);
    assert!(budget.gate_doors == 8);
}

#[test]
fn water_is_flat_and_below_the_wall_base() {
    let water = water_mesh();
    assert!(!water.indices.is_empty());
    for vertex in &water.verts {
        assert!(vertex.pos[1].abs() < 1.0, "water sits on the river datum");
        assert!(vertex.normal[1] > 0.9, "water faces up");
    }
}

/// Block pieces must partition the authored mesh: every triangle appears
/// once, so splitting can never add or drop wall, street or ground geometry.
#[test]
fn render_blocks_partition_the_authored_meshes() {
    let wall_source: usize = wall_runs()
        .iter()
        .map(|run| run.mesh.indices.len() / 3)
        .sum();
    let wall_blocks: usize = wall_render_blocks()
        .iter()
        .map(|block| block.mesh.indices.len() / 3)
        .sum();
    assert_eq!(wall_blocks, wall_source, "wall blocks must cover the runs");
    let street_blocks: usize = street_render_blocks()
        .iter()
        .map(|block| block.mesh.indices.len() / 3)
        .sum();
    assert_eq!(
        street_blocks,
        expansion_streets().indices.len() / 3,
        "street blocks must cover the ribbon mesh"
    );
    let ground_blocks: usize = ground_render_blocks()
        .iter()
        .map(|block| block.mesh.indices.len() / 3)
        .sum();
    assert_eq!(
        ground_blocks,
        expansion_ground().indices.len() / 3,
        "ground blocks must cover the extension plate"
    );
    assert!(wall_render_blocks().len() > 1, "the wall must be split");
}

/// Every block's geometry stays inside the square its block coordinate
/// names, allowing the widest triangle (a gatehouse face or a 30 m street
/// band) to overhang its boundary by half its own size.
#[test]
fn render_blocks_stay_inside_their_grid_square() {
    let check = |block: &SurfaceBlock, block_m: f32, slack: f32| {
        let origin_x = f32::from(block.bx) * block_m;
        let origin_z = f32::from(block.bz) * block_m;
        assert!(
            block.aabb.min.x >= origin_x - slack && block.aabb.max.x <= origin_x + block_m + slack,
            "block ({}, {}) leaves its x square: {:?}",
            block.bx,
            block.bz,
            block.aabb
        );
        assert!(
            block.aabb.min.z >= origin_z - slack && block.aabb.max.z <= origin_z + block_m + slack,
            "block ({}, {}) leaves its z square: {:?}",
            block.bx,
            block.bz,
            block.aabb
        );
    };
    for block in wall_render_blocks() {
        check(block, WALL_BLOCK_M, 32.0);
    }
    for block in street_render_blocks().iter().chain(ground_render_blocks()) {
        check(block, SURFACE_BLOCK_M, 32.0);
    }
}

/// The v0.2.10 distance rules must actually reject real wall geometry. City
/// blocks are all "building" tier by extent, so the reduction comes from the
/// per-block frustum test plus the grid horizon: the test proves the block
/// list shrinks at both measured poses, and that the horizon itself is a real
/// cull distance.
#[test]
fn wall_blocks_cull_at_the_plaza_and_a_gate() {
    use crate::city_chunks::chunk_lod;
    use engine_render::{Frustum, distance_allows};

    let pose = |eye: Vec3, target: Vec3| {
        let proj = glam::camera::rh::proj::vulkan::perspective(
            74f32.to_radians(),
            16.0 / 9.0,
            0.1,
            2000.0,
        );
        let view = glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        (proj * view, eye)
    };
    let plaza = pose(Vec3::new(352.8, 82.7, 710.7), Vec3::new(352.8, 96.0, 660.0));
    let gate = pose(
        Vec3::new(480.0, 33.0, 1509.0),
        Vec3::new(480.0, 40.0, 1550.0),
    );
    for (label, (view_proj, eye)) in [("plaza", plaza), ("gate", gate)] {
        let frustum = Frustum::from_view_proj(view_proj);
        let mut admitted = 0usize;
        for block in wall_render_blocks() {
            let center = block.aabb.center();
            let radius = block.aabb.half_extents().length();
            if distance_allows(eye, center, radius, 1.0).is_some()
                && frustum.intersects_sphere(center, radius)
            {
                admitted += 1;
            }
        }
        assert!(admitted > 0, "no wall block visible at the {label}");
        assert!(
            admitted < wall_render_blocks().len(),
            "the block list did not shrink at the {label}"
        );
    }
    // The grid horizon is a real cull distance on the surface ladder: just
    // inside it the block resolves, just outside it never does.
    let group = crate::city_chunks::surface_lod_group(
        0,
        Aabb::from_center_half(Vec3::ZERO, Vec3::splat(256.0)),
    );
    let inside = Vec3::new(chunk_lod::SURFACE_MAX_DIST - 1.0, 0.0, 0.0);
    let outside = Vec3::new(chunk_lod::SURFACE_MAX_DIST + 1.0, 0.0, 0.0);
    assert!(group.select(inside, Vec3::ZERO, 1.0).is_some());
    assert!(
        group.select(outside, Vec3::ZERO, 1.0).is_none(),
        "a surface block past the grid horizon must be culled"
    );
    assert!(chunk_lod::SURFACE_MAX_DIST < engine_render::BUILDING_MAX_DIST);
}

#[test]
fn raffles_city_replaces_placeholders_with_8_towers_and_300m_crystal() {
    let c = city();
    let rc_plan = c
        .chunk_plans
        .iter()
        .find(|p| p.cx == 9 && p.cz == -2)
        .expect("chunk (9, -2) must contain Raffles City");
    let mut max_y = f32::MIN;
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    for b in &rc_plan.mesh.high_batches {
        for v in &b.mesh.verts {
            max_y = max_y.max(v.pos[1]);
            min_x = min_x.min(v.pos[0]);
            max_x = max_x.max(v.pos[0]);
        }
    }
    assert!(
        max_y >= 380.0,
        "Raffles City front sail towers must reach ~390.5 m ASL-datum, got {max_y}"
    );
    assert!(
        max_x - min_x >= 295.0,
        "Raffles City complex + 300 m Crystal skybridge must span >= 295 m, got {}",
        max_x - min_x
    );
    let mut flipped = 0usize;
    for b in &rc_plan.mesh.high_batches {
        for tri in b.mesh.indices.chunks_exact(3) {
            let a = Vec3::from(b.mesh.verts[tri[0] as usize].pos);
            let b_p = Vec3::from(b.mesh.verts[tri[1] as usize].pos);
            let c_p = Vec3::from(b.mesh.verts[tri[2] as usize].pos);
            let gn = (b_p - a).cross(c_p - a);
            let vn = Vec3::from(b.mesh.verts[tri[0] as usize].normal);
            if gn.length_squared() > 1e-6 && gn.dot(vn) < 0.0 {
                flipped += 1;
            }
        }
    }
    assert_eq!(flipped, 0, "Raffles City mesh must have zero flipped faces");
    let ctm = crate::subway_line1::STATIONS[3].entrance_xz;
    assert!(
        ctm[1] > -155.0,
        "Chaotianmen entrance must be clear south of the Raffles City podium, got z={}",
        ctm[1]
    );
}

/// P0E: the Raffles City podium batch carries a granite plaza apron around the
/// tower base, UV-tiled to the Wave-0 `granite_slabs` 2.4 m set and kept clear
/// of the Chaotianmen subway entrance.
#[test]
fn raffles_city_plaza_uses_the_wave0_ground_tile() {
    let c = city();
    let rc_plan = c
        .chunk_plans
        .iter()
        .find(|p| p.cx == 9 && p.cz == -2)
        .expect("chunk (9, -2) must contain Raffles City");
    let podium = rc_plan
        .mesh
        .high_batches
        .iter()
        .find(|b| b.material == FacadeMaterial::TerrazzoPodiumStone)
        .expect("Raffles City podium batch");
    let mut plaza_verts = 0usize;
    let mut plaza_max_z = f32::MIN;
    for v in &podium.mesh.verts {
        let upward = v.normal[1] > 0.99;
        let at_terrace = (v.pos[1] - 36.0).abs() < 3.0;
        let tile_uv = (v.uv[0] * super::raffles_city::RAFFLES_PLAZA_TILE_M - v.pos[0]).abs() < 1e-2
            && (v.uv[1] * super::raffles_city::RAFFLES_PLAZA_TILE_M - v.pos[2]).abs() < 1e-2;
        if upward && at_terrace && tile_uv {
            plaza_verts += 1;
            plaza_max_z = plaza_max_z.max(v.pos[2]);
        }
    }
    assert!(
        plaza_verts >= 16,
        "expected a plaza apron ring in the podium batch, found {plaza_verts} verts"
    );
    assert_eq!(
        super::raffles_city::RAFFLES_PLAZA_GROUND_SET,
        "granite_slabs"
    );
    assert!(
        plaza_max_z < -128.0,
        "Raffles City plaza must stay inside its chunk (north of z = -128), got z={plaza_max_z}"
    );
}
