// v0.3.2 shader chunk: analytic interior parallax mapping (prefix `ip_`).
// Renders fake 3D rooms behind vertical skyscraper/curtain-wall windows with
// zero extra textures and minimal ALU cost:
//   * World-space room grid (`3.2 m` wide x `3.8 m` tall x `4.2 m` deep)
//   * Exact ray-box intersection against back wall, floor, ceiling, side walls
//   * Randomized lit/unlit occupancy (warm residential, cool office, subtle neon,
//     dark unoccupied), recessed corner AO, and horizontal venetian blinds
//   * C1-smooth fade by viewing angle, distance, and daylight factor.
//
// Only uses WGSL builtins and types from common.wgsl.

fn ip_hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

/// Evaluates a single recessed 3D room behind a vertical architectural window.
///
/// * `world_pos`  - fragment world position (metres)
/// * `world_n`    - outward geometric/shading normal (must be mostly vertical wall)
/// * `view_dir`   - unit vector from fragment toward camera
/// * `rough`      - surface roughness (only low-roughness window panes receive depth)
/// * `metallic`   - metallic factor (bare polished steel/gold exempt)
/// * `cam_pos`    - camera world position (metres) for distance fading
/// * `day_fac`    - 0.0 at night/dusk, 1.0 at bright midday
///
/// Returns additive linear radiance to blend into the window behind Fresnel reflection.
fn ip_eval_window(
    world_pos: vec3<f32>,
    world_n: vec3<f32>,
    view_dir: vec3<f32>,
    rough: f32,
    metallic: f32,
    cam_pos: vec3<f32>,
    day_fac: f32,
) -> vec3<f32> {
    // Only vertical building walls above street plinth level.
    let wall_mask = 1.0 - smoothstep(0.22, 0.45, abs(world_n.y));
    let glass_mask = 1.0 - smoothstep(0.22, 0.48, rough);
    let dielec_mask = 1.0 - smoothstep(0.32, 0.58, metallic);
    let height_mask = smoothstep(5.5, 10.5, world_pos.y);
    let dist_fade = 1.0 - smoothstep(140.0, 260.0, length(world_pos - cam_pos));
    let w = wall_mask * glass_mask * dielec_mask * height_mask * dist_fade;
    if (w < 0.004) {
        return vec3<f32>(0.0);
    }

    // Build orthonormal wall basis: `t_u` horizontal along facade, `t_v` world up, `t_n` outward.
    let t_n = normalize(vec3<f32>(world_n.x, 0.0, world_n.z));
    let t_v = vec3<f32>(0.0, 1.0, 0.0);
    let t_u = normalize(cross(t_v, t_n));

    // Room cell dimensions (metres): realistic Chongqing office / apartment bay.
    let room_size = vec3<f32>(3.2, 3.8, 4.2);
    let u_coord = dot(world_pos, t_u) / room_size.x;
    let v_coord = world_pos.y / room_size.y;
    let cell = floor(vec2<f32>(u_coord, v_coord));
    let uv = fract(vec2<f32>(u_coord, v_coord));

    // Keep thin structural mullion / spandrel bars opaque (no interior depth on frame).
    let frame_u = smoothstep(0.05, 0.09, uv.x) * (1.0 - smoothstep(0.91, 0.95, uv.x));
    let frame_v = smoothstep(0.07, 0.13, uv.y) * (1.0 - smoothstep(0.84, 0.91, uv.y));
    let pane_mask = frame_u * frame_v;
    if (pane_mask < 0.01) {
        return vec3<f32>(0.0);
    }

    // Transform incoming view ray (`-view_dir`, pointing INTO the room) into room-local [0,1]x[0,1]x[0,depth].
    let ray_world = -normalize(view_dir);
    let ray_u = dot(ray_world, t_u);
    let ray_v = ray_world.y;
    let ray_d = dot(ray_world, -t_n); // > 0 going deeper inside the room
    if (ray_d <= 0.02) {
        return vec3<f32>(0.0);
    }

    // Distance in ray parameter to each interior room plane (normalised by `room_size`).
    let inv_u = ray_u / room_size.x;
    let inv_v = ray_v / room_size.y;
    let inv_d = ray_d / room_size.z;

    let t_wall_u = select((0.0 - uv.x) / inv_u, (1.0 - uv.x) / inv_u, inv_u > 0.0);
    let t_wall_v = select((0.0 - uv.y) / inv_v, (1.0 - uv.y) / inv_v, inv_v > 0.0);
    let t_back = 1.0 / max(inv_d, 0.001);

    let safe_tu = select(1e6, t_wall_u, abs(inv_u) > 1e-4);
    let safe_tv = select(1e6, t_wall_v, abs(inv_v) > 1e-4);
    let t_hit = min(t_back, min(safe_tu, safe_tv));

    let hit_u = clamp(uv.x + inv_u * t_hit, 0.0, 1.0);
    let hit_v = clamp(uv.y + inv_v * t_hit, 0.0, 1.0);
    let hit_d = clamp(inv_d * t_hit, 0.0, 1.0);

    // Deterministic per-room traits with subtle per-floor clustering so late
    // at night only ~18% of skyscraper windows are lit (realistic quiet offices).
    let rnd_occ = ip_hash21(cell + vec2<f32>(11.7, 3.1));
    let floor_occ = ip_hash21(vec2<f32>(cell.y * 0.71, floor(cell.x * 0.25) + 5.3));
    let occ_score = rnd_occ * 0.78 + floor_occ * 0.22;
    let rnd_col = ip_hash21(cell * 1.37 + vec2<f32>(4.9, 19.3));
    let rnd_bld = ip_hash21(cell * 0.73 + vec2<f32>(29.1, 7.4));

    // Occupancy: ~18% lit rooms at night, most offices dark.
    let is_lit = occ_score > 0.78;
    let lit_gain = select(0.025, mix(0.32, 1.05, smoothstep(0.78, 0.96, occ_score)), is_lit);

    // Interior light temperature palette (warm apartment, cool office, subtle cyan/amber accent).
    let warm = vec3<f32>(1.00, 0.72, 0.40);
    let cool = vec3<f32>(0.68, 0.84, 1.00);
    let amber = vec3<f32>(1.00, 0.56, 0.24);
    let teal = vec3<f32>(0.36, 0.86, 0.92);
    var room_col = mix(warm, cool, step(0.48, rnd_col));
    if (rnd_col > 0.90) {
        room_col = mix(amber, teal, step(0.95, rnd_col));
    }

    // Surface shading inside the fake box: bright ceiling strip, mid back wall, darker floor.
    let is_back = abs(t_hit - t_back) < 1e-3;
    let is_floor = !is_back && abs(t_hit - safe_tv) < 1e-3 && inv_v < 0.0;
    let is_ceil = !is_back && abs(t_hit - safe_tv) < 1e-3 && inv_v > 0.0;

    var surf = 0.52;
    if (is_ceil) {
        // Overhead fluorescent/LED panel right inside the room.
        let panel = smoothstep(0.22, 0.42, hit_u) * (1.0 - smoothstep(0.58, 0.78, hit_u))
            * smoothstep(0.25, 0.40, hit_d) * (1.0 - smoothstep(0.65, 0.82, hit_d));
        surf = 0.36 + panel * 0.95;
    } else if (is_floor) {
        surf = 0.22 + 0.12 * (1.0 - hit_d);
    } else if (is_back) {
        // Subtle partition / desk band along the lower half of the back wall.
        let desk = smoothstep(0.26, 0.30, hit_v);
        surf = mix(0.28, 0.62, desk);
    } else {
        // Side wall gradient toward the room interior.
        surf = mix(0.46, 0.28, hit_d);
    }

    // Soft corner AO where walls/ceiling/floor meet.
    let edge_u = min(hit_u, 1.0 - hit_u);
    let edge_v = min(hit_v, 1.0 - hit_v);
    let corner_ao = clamp(smoothstep(0.0, 0.18, edge_u + edge_v * 0.35) * 0.5 + 0.5, 0.42, 1.0);
    let depth_ao = mix(1.0, 0.55, hit_d * hit_d);

    // Occasional horizontal venetian blinds on the upper window pane.
    let blind_drop = mix(0.0, 0.52, step(0.62, rnd_bld));
    let in_blind = step(1.0 - blind_drop, uv.y);
    let slats = 0.78 + 0.22 * sin(uv.y * 95.0);
    let blind_fac = mix(1.0, slats * 0.52, in_blind);

    // Fresnel transmittance: look straight in -> see deep 3D rooms; grazing -> sky reflection wins.
    let ndotv = clamp(dot(t_n, normalize(view_dir)), 0.0, 1.0);
    let transmit = mix(0.22, 1.0, pow(ndotv, 0.7));

    // Scale gently by day/night (bright at dusk/night, subtle depth inside daylight glass).
    let time_gain = mix(0.92, 0.22, day_fac);

    return room_col * surf * lit_gain * corner_ao * depth_ao * blind_fac * transmit * time_gain * pane_mask * w;
}
