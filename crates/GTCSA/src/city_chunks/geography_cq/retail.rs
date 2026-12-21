//! Street-facing shop bays and framed media panels on the square's podiums.
use super::*;

/// One inset quadrant of a 2 × 2 atlas. UVs run down from the upper left.
/// Keep the panel's tangent independent of its compass orientation.
fn panel(mesh: &mut CpuMesh, centre: Vec3, n: Vec3, w: f32, h: f32, cell: usize) {
    let t = Vec3::Y.cross(n);
    let origin = Vec2::new((cell % 2) as f32, (cell / 2) as f32) * 0.5;
    let start = mesh.verts.len() as u32;
    for (x, y) in [(0., 1.), (1., 1.), (1., 0.), (0., 0.)] {
        let pos = centre + t * ((x - 0.5) * w) + Vec3::Y * ((0.5 - y) * h);
        mesh.verts.push(Vertex {
            pos: pos.to_array(),
            normal: n.to_array(),
            uv: (origin + Vec2::splat(0.009) + Vec2::new(x, y) * 0.482).to_array(),
            tangent: t.extend(-1.).to_array(),
        });
    }
    mesh.indices
        .extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
}

pub(super) fn frontages() -> Vec<PropMesh> {
    let empty = || CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let (mut shops, mut posters, mut trim, mut piers) = (empty(), empty(), empty(), empty());
    let mut glazing = empty();
    let square = Vec3::new(MONUMENT_X, 0., MONUMENT_Z);
    for row in lots().chunks.iter().flat_map(|chunk| &chunk.lots) {
        if distance_from_monument(row) > 165. || lot_height(row) < 10. {
            continue;
        }
        let seed = lot_hash(row) as usize;
        let grade = lot_base_y(row);
        let top = grade + lot_height(row) * TIER_SHARES[lot_tiers(row) as usize - 1][0];
        for (side, (base, n, half)) in tower_faces(row, grade).into_iter().enumerate() {
            let toward = (square - base).with_y(0.);
            if n.dot(toward.normalize_or_zero()) < 0.04 || toward.length() > 124. {
                continue;
            }
            // Leave the rounded parcel corners exposed.
            let span = half - 3.0;
            let count = (span * 2. / 7.8).round() as usize;
            if count < 2 {
                continue;
            }
            let pitch = 2. * span / count as f32;
            let t = Vec3::Y.cross(n);
            let yaw = n.z.atan2(n.x);
            let at = |x: f32, y: f32, d: f32| (base + t * x + n * d).with_y(y);
            let bar = |out: &mut CpuMesh, x: f32, y: f32, d: f32, w: f32, h: f32, depth: f32| {
                let p = at(x, y, d);
                yaw_box(
                    out,
                    p.x,
                    p.z,
                    y - h * 0.5,
                    y + h * 0.5,
                    w * 0.5,
                    depth * 0.5,
                    yaw,
                );
            };
            let lintel = grade + 5.9;
            for k in 0..=count {
                let x = -span + k as f32 * pitch;
                let p = at(x, 0., 0.5);
                let sill = terrain_y(p.x, p.z) - 0.1;
                bar(
                    &mut piers,
                    x,
                    (lintel + sill) * 0.5,
                    0.46,
                    0.48,
                    lintel - sill,
                    0.74,
                );
                if k == count {
                    break;
                }
                let mid = x + pitch * 0.5;
                let p = at(mid, 0., 0.38);
                let floor = terrain_y(p.x, p.z) - 0.04;
                let cell = (seed + side + k * 3 + (k / 4) * 2) % 4;
                panel(
                    &mut shops,
                    at(mid, (lintel + floor) * 0.5, 0.38),
                    n,
                    pitch - 0.40,
                    lintel - floor,
                    cell,
                );
                // Projecting fascia over the glazing and two door stiles.
                bar(&mut trim, mid, lintel - 1.47, 0.82, pitch - 0.46, 0.15, 1.0);
                for s in [-1., 1.] {
                    bar(
                        &mut trim,
                        mid + s * pitch * 0.155,
                        (floor + lintel - 1.5) * 0.5,
                        0.42,
                        0.065,
                        lintel - 1.5 - floor,
                        0.12,
                    );
                }
            }
            bar(
                &mut trim,
                0.,
                lintel + 0.18,
                0.52,
                span * 2. + 0.8,
                0.36,
                1.12,
            );
            // Mullions, shelf bands and deep jambs break up the upper glass.
            let roof = (top - 0.45).min(grade + 27.);
            // Four panes per bay and four floors per repeat. Locate the
            // silver spandrel at each shelf, regardless of the building yaw.
            let first = glazing.verts.len();
            let left = at(-span, lintel, 0.13);
            let right = at(span, lintel, 0.13);
            prop_quad(
                &mut glazing,
                [left, right, right.with_y(roof), left.with_y(roof)],
                n,
            );
            for vertex in &mut glazing.verts[first..] {
                let p = Vec3::from(vertex.pos);
                vertex.uv = [(p - left).dot(t) / (pitch * 2.), (lintel - p.y) / 16.8];
                vertex.tangent = t.extend(-1.).to_array();
            }
            for k in 0..=count * 2 {
                let x = -span + k as f32 * pitch * 0.5;
                bar(
                    &mut trim,
                    x,
                    (roof + lintel) * 0.5,
                    0.20,
                    0.16,
                    roof - lintel,
                    0.42,
                );
            }
            let mut y = lintel + 4.2;
            while y < roof {
                bar(&mut trim, 0., y, 0.24, span * 2., 0.22, 0.54);
                y += 4.2;
            }
            // Projecting stone piers and a recessed service floor separate
            // the office shaft from the Times Square retail podium.
            if row.osm_id == Some(412612144) && top > roof + 6. {
                let height = top - roof;
                for k in 0..=count {
                    let x = -span + k as f32 * pitch;
                    let width = if k % 3 == 0 { 0.62 } else { 0.26 };
                    bar(
                        &mut piers,
                        x,
                        roof + height * 0.5,
                        0.22,
                        width,
                        height,
                        0.64,
                    );
                    bar(
                        &mut trim,
                        x,
                        roof + height * 0.5,
                        0.57,
                        width * 0.5,
                        height,
                        0.12,
                    );
                }
                for y in [roof, roof + 3.6, top - 0.6] {
                    bar(&mut piers, 0., y, 0.32, span * 2., 0.52, 0.90);
                }
                for louvre in 1..8 {
                    bar(
                        &mut trim,
                        0.,
                        roof + 0.45 * louvre as f32,
                        0.34,
                        span * 2.,
                        0.19,
                        0.62,
                    );
                }
            }
            let h = (roof - lintel - 1.6).min(span * 1.24).min(17.);
            if h < 4.0 {
                continue;
            }
            let w = (h * 0.88).min(span * 1.4);
            let x = if (seed + side) % 2 == 0 { 1. } else { -1. } * (span - w * 0.5 - 0.6);
            let y = lintel + 1.0 + h * 0.5;
            bar(&mut trim, x, y, 0.59, w + 0.6, h + 0.6, 0.48);
            panel(&mut posters, at(x, y, 0.86), n, w, h, (seed + side) % 4);
            for s in [-1., 1.] {
                bar(
                    &mut piers,
                    x + s * (w * 0.5 + 0.23),
                    y,
                    0.6,
                    0.42,
                    h + 1.,
                    0.9,
                );
                bar(&mut piers, x, y + s * (h * 0.5 + 0.23), 0.6, w, 0.42, 0.9);
            }
        }
    }
    // The western block sits beyond the shop radius. Break its blank
    // upper wall into inset window strips with cast-stone hoods and jambs.
    if let Some(row) = lot_by_osm(1179975775) {
        let grade = lot_base_y(row);
        let top = grade + lot_height(row) * TIER_SHARES[lot_tiers(row) as usize - 1][0];
        for (base, n, half) in tower_faces(row, grade) {
            if n.dot(square - base) <= 0. {
                continue;
            }
            let t = Vec3::Y.cross(n);
            let span = half - 4.;
            let bays = (span * 2. / 8.).round() as usize;
            let pitch = span * 2. / bays as f32;
            let yaw = n.z.atan2(n.x);
            let mut sill = grade + 6.;
            while sill + 3.6 < top {
                let left = (base - t * span + n * 0.14).with_y(sill);
                let right = left + t * (span * 2.);
                let first = glazing.verts.len();
                let up = Vec3::Y * 3.6;
                prop_quad(&mut glazing, [left, right, right + up, left + up], n);
                for vertex in &mut glazing.verts[first..] {
                    let delta = Vec3::from(vertex.pos) - left;
                    vertex.uv = [delta.dot(t) / (2. * pitch), (3.6 - delta.y) / 16.8];
                    vertex.tangent = t.extend(-1.).to_array();
                }
                let hood = base + n * 0.36;
                yaw_box(
                    &mut piers,
                    hood.x,
                    hood.z,
                    sill + 3.6,
                    sill + 4.16,
                    span + 0.3,
                    0.5,
                    yaw,
                );
                sill += 4.2;
            }
            for k in 0..=bays {
                let p = base + n * 0.26 + t * (k as f32 * pitch - span);
                yaw_box(&mut piers, p.x, p.z, grade + 5.6, sill, 0.30, 0.42, yaw);
            }
        }
    }
    for mesh in [&mut trim, &mut piers] {
        repair_winding(mesh);
        reproject_uvs(mesh, 2.4);
    }
    vec![
        PropMesh::textured(
            glazing,
            "cq_retail_glass",
            0.35,
            0.,
            Vec3::splat(1.04),
            false,
        ),
        PropMesh::textured(shops, "cq_retail", 0.35, 0., Vec3::splat(1.66), false),
        PropMesh::textured(
            posters,
            "cq_led_campaign",
            0.48,
            0.,
            Vec3::splat(1.63),
            false,
        ),
        PropMesh::textured(
            trim,
            "cq_painted_metal",
            0.36,
            0.55,
            Vec3::splat(0.57),
            false,
        ),
        PropMesh::textured(
            piers,
            "cq_monument_stone",
            0.62,
            0.,
            Vec3::new(0.84, 0.74, 0.58),
            false,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_faces_keep_signs_upright_and_inside_their_atlas_cells() {
        let parts = frontages();
        for part in &parts {
            assert!(!part.mesh.indices.is_empty());
            assert_eq!(archetypes::outward_winding_errors(&part.mesh), 0);
            if !matches!(part.texture, Some("cq_retail" | "cq_led_campaign")) {
                continue;
            }
            for face in part.mesh.verts.chunks_exact(4) {
                let cell = |v: &Vertex| v.uv.map(|x| (x * 2.).floor());
                assert!(face.iter().all(|v| cell(v) == cell(&face[0])));
                assert!(face[0].uv[1] > face[3].uv[1]);
                assert!(face[0].pos[1] < face[3].pos[1]);
                assert!(face[0].uv[0] < face[1].uv[0]);
            }
        }
    }
}
