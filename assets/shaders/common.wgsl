struct FrameUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    cam_pos: vec4<f32>,         // xyz = cam pos, w = time
    sun_dir: vec4<f32>,         // xyz = normalized toward sun, w = sun intensity
    sun_color: vec4<f32>,       // rgb = sun color, w = time_of_day [0..24]
    sky_zenith: vec4<f32>,      // rgb = zenith color, w = snow_intensity
    sky_horizon: vec4<f32>,     // rgb = horizon color, w = exposure
    flash_params: vec4<f32>,    // x = flashbang alpha, y = damage vignette, z = indoor_factor, w = fxaa_enabled
    post_params: vec4<f32>,     // x = streak strength, y = grain strength, z = grade enabled, w = spare
    cascade_splits: vec4<f32>,  // split distances for 4 CSM cascades
    cascade_mats: array<mat4x4<f32>, 4>,
    probe_grid_min: vec4<f32>,  // xyz = grid min, w = cell size
    probe_grid_dims: vec4<u32>, // xyz = dims, w = num_local_lights
    smoke_bounds_min: vec4<f32>,// xyz = active smoke volume min, w = active (0 or 1)
    smoke_bounds_size: vec4<f32>,// xyz = world size of smoke grid, w = voxel density scale
    player_shadow_a: vec4<f32>, // xyz = hips world pos, w = active (1 or 0)
    player_shadow_b: vec4<f32>, // xyz = head world pos, w = capsule radius
    player_foot_l: vec4<f32>,   // xyz = FootL world pos, w = ground_y
    player_foot_r: vec4<f32>,   // xyz = FootR world pos, w = bullet_time [0..1]
    laser_a: vec4<f32>,         // xyz = beam muzzle, w = beam intensity (0 = off)
    laser_b: vec4<f32>,         // xyz = beam hit point, w = IR weight [0..1]
    spot_pos: vec4<f32>,        // xyz = flashlight pos, w = range
    spot_dir: vec4<f32>,        // xyz = cone axis, w = cos(outer half-angle)
    spot_color: vec4<f32>,      // rgb = flashlight colour, w = intensity (0 = off)
    weather: vec4<f32>,         // x = mode (0 clear / 1 snow / 2 rain), y = precip, z = wind, w = wetness
};

struct LocalLight {
    pos_radius: vec4<f32>,   // xyz = pos, w = radius
    color_int: vec4<f32>,    // rgb = color, w = intensity
};

struct ModelUniform {
    model: mat4x4<f32>,
    tint_snow: vec4<f32>, // rgb = tint, w = snow_accumulate_weight
};
