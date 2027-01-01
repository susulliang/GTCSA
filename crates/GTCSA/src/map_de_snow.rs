use engine_core::{Aabb, MaterialKind};
use engine_physics::world::ColliderKind;
use engine_physics::{
    AnchorMode, ColliderTag, DestructionSystem, FractureProp, HybridPhysicsWorld, RawVoxelMesh,
    VoxelWall,
};
use engine_render::{
    CpuMesh, DebrisShapeKind, DrawCmd, GpuMesh, LocalLightGpu, PbrMaterial, Renderer, Vertex,
    fracture_cpu_mesh, procedural_debris_cpu,
};
use glam::{Mat4, Vec2, Vec3};

pub struct StaticBox {
    pub center: Vec3,
    pub half: Vec3,
    pub material_id: usize,
    pub tint: Vec3,
    pub snow_weight: f32,
}

pub struct PropMeshInstance {
    pub mesh_id: usize,
    pub material_id: usize,
    pub model: Mat4,
    pub tint: Vec3,
    pub snow_weight: f32,
}

// The snow-compound-only materials/lamp mesh are unused now that the HK map is
// the sole playable map; they stay on the shared asset bundle for the builder.
#[allow(dead_code)]
pub struct MapAssets {
    pub box_mesh: usize,
    pub sphere_mesh: usize,
    pub ak47_mesh: usize,
    pub m4a1_mesh: usize,
    pub sniper_mesh: usize,
    pub smg_mesh: usize,
    pub shotgun_mesh: usize,
    pub pistol_mesh: usize,
    pub knife_mesh: usize,
    pub frag_mesh: usize,
    pub smoke_mesh: usize,
    pub flash_mesh: usize,
    pub c4_mesh: usize,
    pub lamp_mesh: usize,
    pub decal_quad_mesh: usize,
    pub spark_quad_mesh: usize,
    pub shard_meshes: [usize; 18],

    pub mat_snow: usize,
    pub mat_concrete: usize,
    pub mat_ceramic: usize,
    pub mat_wood: usize,
    pub mat_brick: usize,
    pub mat_metal: usize,
    pub mat_glass: usize,
    pub mat_gun_dark: usize,
    pub mat_ak47: usize,
    pub mat_m4a1: usize,
    pub mat_sniper: usize,
    pub mat_smg: usize,
    pub mat_shotgun: usize,
    pub mat_pistol: usize,
    pub mat_frag: usize,
    pub mat_smoke: usize,
    pub mat_flash: usize,
    pub mat_c4: usize,
    pub mat_tracer: usize,
    pub mat_spark_dot: usize,
    pub mat_hole_concrete: usize,
    pub mat_hole_metal: usize,
    pub mat_hole_wood: usize,
    pub mat_bot_t: usize,
    pub mat_bot_ct: usize,
}

pub struct DeSnowMap {
    pub assets: MapAssets,
    pub static_boxes: Vec<StaticBox>,
    pub static_aabbs: Vec<Aabb>,
    #[allow(dead_code)]
    pub roof_aabbs: Vec<Aabb>,
    pub indoor_zones: Vec<Aabb>,
    pub prop_visuals: Vec<PropMeshInstance>,
    pub map_lamps: Vec<LocalLightGpu>,
    pub bomb_sites: [Vec3; 2],
    pub spawn_ct: Vec3,
    #[allow(dead_code)]
    pub spawn_t: Vec3,
    pub bot_waypoints: Vec<Vec3>,
}

impl DeSnowMap {
    /// Legacy procedural snow compound. The v0.2.2 branch ships the HK map
    /// only, so this builder is retained as the shared map-construction
    /// reference but is no longer reachable from the CLI.
    #[allow(dead_code)]
    pub fn build(
        renderer: &mut Renderer,
        physics: &mut HybridPhysicsWorld,
        destruction: &mut DestructionSystem,
    ) -> Self {
        let assets = load_map_assets(renderer);

        let mut static_boxes = Vec::new();
        let mut static_aabbs = Vec::new();
        let mut roof_aabbs = Vec::new();
        let mut indoor_zones = Vec::new();
        let mut prop_visuals = Vec::new();

        let mut add_static = |center: Vec3,
                              half: Vec3,
                              mat_kind: MaterialKind,
                              mat_id: usize,
                              tint: Vec3,
                              snow_w: f32,
                              is_roof: bool| {
            physics.add_static_box(
                center,
                half,
                ColliderTag {
                    kind: ColliderKind::StaticWorld,
                    id: 0,
                    material: mat_kind,
                },
            );
            let aabb = Aabb::from_center_half(center, half);
            static_aabbs.push(aabb);
            if is_roof {
                roof_aabbs.push(aabb);
            }
            static_boxes.push(StaticBox {
                center,
                half,
                material_id: mat_id,
                tint,
                snow_weight: snow_w,
            });
        };

        // 1. Snow Ground, Perimeter Bounds & Bunker Floor/Roof
        add_static(
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(34.0, 0.5, 34.0),
            MaterialKind::Snow,
            assets.mat_snow,
            Vec3::ONE,
            1.0,
            false,
        );
        add_static(
            Vec3::new(0.0, 3.0, -32.0),
            Vec3::new(34.0, 3.5, 1.0),
            MaterialKind::Stone,
            assets.mat_brick,
            Vec3::splat(0.75),
            0.7,
            false,
        );
        add_static(
            Vec3::new(0.0, 3.0, 32.0),
            Vec3::new(34.0, 3.5, 1.0),
            MaterialKind::Stone,
            assets.mat_brick,
            Vec3::splat(0.75),
            0.7,
            false,
        );
        add_static(
            Vec3::new(-32.0, 3.0, 0.0),
            Vec3::new(1.0, 3.5, 34.0),
            MaterialKind::Stone,
            assets.mat_brick,
            Vec3::splat(0.75),
            0.7,
            false,
        );
        add_static(
            Vec3::new(32.0, 3.0, 0.0),
            Vec3::new(1.0, 3.5, 34.0),
            MaterialKind::Stone,
            assets.mat_brick,
            Vec3::splat(0.75),
            0.7,
            false,
        );

        // Bunker floor & roof (roof culls indoor snow, traps indoor GI & creates doorway god rays)
        add_static(
            Vec3::new(0.0, 0.05, 0.0),
            Vec3::new(8.2, 0.05, 6.2),
            MaterialKind::Concrete,
            assets.mat_concrete,
            Vec3::splat(0.9),
            0.0,
            false,
        );
        add_static(
            Vec3::new(0.0, 4.45, 0.0),
            Vec3::new(8.5, 0.25, 6.5),
            MaterialKind::Concrete,
            assets.mat_concrete,
            Vec3::splat(0.78),
            1.0,
            true,
        );
        indoor_zones.push(Aabb::from_center_half(
            Vec3::new(0.0, 2.2, 0.0),
            Vec3::new(8.2, 2.2, 6.2),
        ));

        // Site platforms
        add_static(
            Vec3::new(18.0, 0.2, -2.0),
            Vec3::new(6.0, 0.2, 7.0),
            MaterialKind::Concrete,
            assets.mat_concrete,
            Vec3::splat(0.95),
            0.4,
            false,
        );
        add_static(
            Vec3::new(-18.0, 0.2, 2.0),
            Vec3::new(6.0, 0.2, 7.0),
            MaterialKind::Concrete,
            assets.mat_concrete,
            Vec3::splat(0.92),
            0.4,
            false,
        );

        // 2. Full Environmental Procedural Voxel Walls (0.22m jagged fracture grid + floating-island collapse)
        let cs = Vec3::splat(0.22);
        let mut add_voxel_wall = |origin: Vec3,
                                  cell_size: Vec3,
                                  dims: [usize; 3],
                                  anchor: AnchorMode,
                                  outer_mat: MaterialKind,
                                  core_mat: MaterialKind,
                                  outer_mid: usize,
                                  core_mid: usize,
                                  tint: Vec3,
                                  snow_w: f32,
                                  outer_hp: f32,
                                  core_hp: f32,
                                  thin_max: Option<f32>| {
            let id = destruction.voxel_walls.len() as u32;
            let om = renderer.add_mesh(GpuMesh::empty(&renderer.ctx.device, "vw_outer"));
            let cm = renderer.add_mesh(GpuMesh::empty(&renderer.ctx.device, "vw_core"));
            let vw = VoxelWall::new(
                physics, id, origin, cell_size, dims, anchor, outer_mat, core_mat, outer_mid,
                core_mid, om, cm, tint, snow_w, outer_hp, core_hp, thin_max,
            );
            destruction.voxel_walls.push(vw);
        };

        // Matrix-Lobby Ceramic-Tiled Bunker Walls & Corners
        add_voxel_wall(
            Vec3::new(-8.0, 0.0, -6.0),
            cs,
            [25, 19, 3],
            AnchorMode::GroundOnly,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_ceramic,
            assets.mat_concrete,
            Vec3::ONE,
            0.2,
            20.0,
            78.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(2.4, 0.0, -6.0),
            cs,
            [25, 19, 3],
            AnchorMode::GroundOnly,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_ceramic,
            assets.mat_concrete,
            Vec3::ONE,
            0.2,
            20.0,
            78.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(-2.5, 3.08, -6.0),
            cs,
            [22, 5, 3],
            AnchorMode::GroundAndEnds,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_ceramic,
            assets.mat_concrete,
            Vec3::ONE,
            0.2,
            20.0,
            78.0,
            None,
        );
        // South walls flanking doorway
        add_voxel_wall(
            Vec3::new(-8.0, 0.0, 5.44),
            cs,
            [25, 19, 3],
            AnchorMode::GroundOnly,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_ceramic,
            assets.mat_concrete,
            Vec3::ONE,
            0.2,
            20.0,
            78.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(2.4, 0.0, 5.44),
            cs,
            [25, 19, 3],
            AnchorMode::GroundOnly,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_ceramic,
            assets.mat_concrete,
            Vec3::ONE,
            0.2,
            20.0,
            78.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(-2.5, 3.08, 5.44),
            cs,
            [22, 5, 3],
            AnchorMode::GroundAndEnds,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_ceramic,
            assets.mat_concrete,
            Vec3::ONE,
            0.2,
            20.0,
            78.0,
            None,
        );
        // East & West Bunker Walls
        add_voxel_wall(
            Vec3::new(7.4, 0.0, -5.4),
            cs,
            [3, 19, 20],
            AnchorMode::GroundOnly,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_ceramic,
            assets.mat_concrete,
            Vec3::ONE,
            0.2,
            20.0,
            78.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(7.4, 0.0, 1.0),
            cs,
            [3, 19, 20],
            AnchorMode::GroundOnly,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_ceramic,
            assets.mat_concrete,
            Vec3::ONE,
            0.2,
            20.0,
            78.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(-8.0, 0.0, -5.4),
            cs,
            [3, 19, 20],
            AnchorMode::GroundOnly,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_ceramic,
            assets.mat_concrete,
            Vec3::ONE,
            0.2,
            20.0,
            78.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(-8.0, 0.0, 1.0),
            cs,
            [3, 19, 20],
            AnchorMode::GroundOnly,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_ceramic,
            assets.mat_concrete,
            Vec3::ONE,
            0.2,
            20.0,
            78.0,
            None,
        );

        // Matrix Hallway Marble/Ceramic Lobby Pillars
        for px in [-3.8f32, 2.8] {
            for pz in [-2.6f32, 1.8] {
                add_voxel_wall(
                    Vec3::new(px, 0.0, pz),
                    cs,
                    [4, 19, 4],
                    AnchorMode::GroundOnly,
                    MaterialKind::Stone,
                    MaterialKind::Concrete,
                    assets.mat_ceramic,
                    assets.mat_concrete,
                    Vec3::ONE,
                    0.0,
                    16.0,
                    68.0,
                    None,
                );
            }
        }

        // Destructible Snow Walls & Trenches
        add_voxel_wall(
            Vec3::new(-6.0, 0.0, -14.5),
            cs,
            [26, 9, 3],
            AnchorMode::GroundOnly,
            MaterialKind::Snow,
            MaterialKind::Snow,
            assets.mat_snow,
            assets.mat_snow,
            Vec3::ONE,
            1.0,
            14.0,
            32.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(1.5, 0.0, 13.5),
            cs,
            [26, 9, 3],
            AnchorMode::GroundOnly,
            MaterialKind::Snow,
            MaterialKind::Snow,
            assets.mat_snow,
            assets.mat_snow,
            Vec3::ONE,
            1.0,
            14.0,
            32.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(10.5, 0.0, -10.5),
            cs,
            [22, 11, 3],
            AnchorMode::GroundOnly,
            MaterialKind::Snow,
            MaterialKind::Snow,
            assets.mat_snow,
            assets.mat_snow,
            Vec3::ONE,
            1.0,
            14.0,
            36.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(-15.5, 0.0, -7.5),
            cs,
            [20, 10, 3],
            AnchorMode::GroundOnly,
            MaterialKind::Snow,
            MaterialKind::Snow,
            assets.mat_snow,
            assets.mat_snow,
            Vec3::ONE,
            1.0,
            14.0,
            36.0,
            None,
        );

        // Site Brick/Masonry Walls
        add_voxel_wall(
            Vec3::new(12.0, 0.0, -4.0),
            cs,
            [3, 14, 20],
            AnchorMode::GroundOnly,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_brick,
            assets.mat_brick,
            Vec3::splat(0.92),
            0.7,
            24.0,
            72.0,
            None,
        );
        add_voxel_wall(
            Vec3::new(-14.0, 0.0, 4.0),
            cs,
            [3, 14, 20],
            AnchorMode::GroundOnly,
            MaterialKind::Stone,
            MaterialKind::Concrete,
            assets.mat_brick,
            assets.mat_brick,
            Vec3::splat(0.92),
            0.7,
            24.0,
            72.0,
            None,
        );

        // Thin Destructible Wooden Boards (first shots create small bullet holes until integrity fails -> splits apart!)
        let thin_z_wood = Vec3::new(0.14, 0.14, 0.06);
        let thin_x_wood = Vec3::new(0.06, 0.14, 0.14);
        add_voxel_wall(
            Vec3::new(-1.5, 0.0, -11.5),
            thin_z_wood,
            [14, 13, 1],
            AnchorMode::GroundOnly,
            MaterialKind::Wood,
            MaterialKind::Wood,
            assets.mat_wood,
            assets.mat_wood,
            Vec3::new(0.95, 0.85, 0.72),
            0.15,
            10.0,
            10.0,
            Some(90.0),
        );
        add_voxel_wall(
            Vec3::new(3.2, 0.0, -9.2),
            thin_z_wood,
            [12, 12, 1],
            AnchorMode::GroundOnly,
            MaterialKind::Wood,
            MaterialKind::Wood,
            assets.mat_wood,
            assets.mat_wood,
            Vec3::new(0.95, 0.85, 0.72),
            0.15,
            10.0,
            10.0,
            Some(90.0),
        );
        add_voxel_wall(
            Vec3::new(-7.8, 0.0, -0.9),
            thin_x_wood,
            [1, 16, 13],
            AnchorMode::GroundOnly,
            MaterialKind::Wood,
            MaterialKind::Wood,
            assets.mat_wood,
            assets.mat_wood,
            Vec3::new(0.92, 0.82, 0.7),
            0.1,
            10.0,
            10.0,
            Some(100.0),
        );
        add_voxel_wall(
            Vec3::new(15.5, 0.2, 1.5),
            thin_z_wood,
            [12, 12, 1],
            AnchorMode::GroundOnly,
            MaterialKind::Wood,
            MaterialKind::Wood,
            assets.mat_wood,
            assets.mat_wood,
            Vec3::new(0.95, 0.85, 0.72),
            0.15,
            10.0,
            10.0,
            Some(90.0),
        );

        // Thin Destructible Metal Boards (shield plates — lighter bullets leave small holes/dents, heavier fire buckles & splits them!)
        let thin_z_metal = Vec3::new(0.15, 0.15, 0.06);
        let thin_x_metal = Vec3::new(0.06, 0.15, 0.15);
        add_voxel_wall(
            Vec3::new(-4.5, 0.0, -9.5),
            thin_z_metal,
            [11, 12, 1],
            AnchorMode::GroundOnly,
            MaterialKind::Metal,
            MaterialKind::Metal,
            assets.mat_metal,
            assets.mat_metal,
            Vec3::new(0.75, 0.82, 0.90),
            0.2,
            14.0,
            14.0,
            Some(155.0),
        );
        add_voxel_wall(
            Vec3::new(8.5, 0.0, -12.5),
            thin_z_metal,
            [11, 12, 1],
            AnchorMode::GroundOnly,
            MaterialKind::Metal,
            MaterialKind::Metal,
            assets.mat_metal,
            assets.mat_metal,
            Vec3::new(0.75, 0.82, 0.90),
            0.2,
            14.0,
            14.0,
            Some(155.0),
        );
        add_voxel_wall(
            Vec3::new(-16.0, 0.2, -1.8),
            thin_x_metal,
            [1, 12, 11],
            AnchorMode::GroundOnly,
            MaterialKind::Metal,
            MaterialKind::Metal,
            assets.mat_metal,
            assets.mat_metal,
            Vec3::new(0.75, 0.82, 0.90),
            0.2,
            14.0,
            14.0,
            Some(155.0),
        );

        // Thin Glass Panel in Bunker East Opening (first bullet punches hole, next splits pane!)
        add_voxel_wall(
            Vec3::new(7.7, 0.4, -0.9),
            Vec3::new(0.05, 0.16, 0.16),
            [1, 16, 12],
            AnchorMode::GroundOnly,
            MaterialKind::Glass,
            MaterialKind::Glass,
            assets.mat_glass,
            assets.mat_glass,
            Vec3::new(0.6, 0.88, 0.96),
            0.0,
            6.0,
            6.0,
            Some(48.0),
        );

        // 3. Sliced-Model FractureProps (first light shot chips surface; stronger/repeated shots detach original model chunks)
        let crate_cpu = GpuMesh::load_gltf_cpu(
            &crate::runtime_paths::asset_path(
                "assets/models/wooden_military_crate/wooden_military_crate.gltf",
            ),
            1.25,
        )
        .unwrap_or_else(|| GpuMesh::unit_box_cpu(Vec2::ONE));
        let crate_slices = upload_slices(renderer, &fracture_cpu_mesh(&crate_cpu, [2, 2, 2]), 58.0);

        let barrier_cpu = GpuMesh::load_gltf_cpu(
            &crate::runtime_paths::asset_path(
                "assets/models/concrete_road_barrier/concrete_road_barrier.gltf",
            ),
            2.2,
        )
        .unwrap_or_else(|| GpuMesh::unit_box_cpu(Vec2::ONE));
        let barrier_slices =
            upload_slices(renderer, &fracture_cpu_mesh(&barrier_cpu, [3, 2, 1]), 96.0);

        let barrel_cpu = GpuMesh::load_gltf_cpu(
            &crate::runtime_paths::asset_path("assets/models/barrel_03/barrel_03.gltf"),
            1.1,
        )
        .unwrap_or_else(|| GpuMesh::unit_box_cpu(Vec2::ONE));
        let barrel_slices =
            upload_slices(renderer, &fracture_cpu_mesh(&barrel_cpu, [2, 2, 2]), 82.0);

        let mut add_fracture_prop =
            |pos: Vec3,
             mat: MaterialKind,
             mat_id: usize,
             tint: Vec3,
             snow_w: f32,
             slices: &[(usize, Vec3, Vec3, f32)]| {
                let id = destruction.fracture_props.len() as u32;
                destruction.fracture_props.push(FractureProp::new(
                    physics,
                    id,
                    pos,
                    mat,
                    mat_id,
                    tint,
                    snow_w,
                    slices.to_vec(),
                ));
            };

        for cp in [
            Vec3::new(17.2, 0.9, -2.5),
            Vec3::new(19.5, 0.9, 1.2),
            Vec3::new(-17.2, 0.9, 1.5),
            Vec3::new(-19.5, 0.9, -2.0),
            Vec3::new(0.0, 0.65, -2.0),
            Vec3::new(11.5, 0.65, 13.0),
        ] {
            add_fracture_prop(
                cp,
                MaterialKind::Wood,
                assets.mat_wood,
                Vec3::new(0.95, 0.9, 0.82),
                0.45,
                &crate_slices,
            );
        }

        for bp in [
            Vec3::new(14.5, 0.55, 5.0),
            Vec3::new(-14.5, 0.55, -5.0),
            Vec3::new(0.0, 0.55, -17.5),
        ] {
            add_fracture_prop(
                bp,
                MaterialKind::Concrete,
                assets.mat_concrete,
                Vec3::splat(0.92),
                0.7,
                &barrier_slices,
            );
        }

        for brp in [
            Vec3::new(21.0, 0.55, -5.5),
            Vec3::new(-21.0, 0.55, 5.5),
            Vec3::new(5.5, 0.55, -10.0),
        ] {
            add_fracture_prop(
                brp,
                MaterialKind::Metal,
                assets.mat_metal,
                Vec3::new(0.85, 0.45, 0.38),
                0.55,
                &barrel_slices,
            );
        }

        // Cool fluorescent hallway strip lights (Matrix lobby mood) + central lamps
        let mut map_lamps = Vec::new();
        for lp in [Vec3::new(-3.2, 3.9, 0.0), Vec3::new(3.2, 3.9, 0.0)] {
            prop_visuals.push(PropMeshInstance {
                mesh_id: assets.lamp_mesh,
                material_id: assets.mat_metal,
                model: Mat4::from_translation(lp),
                tint: Vec3::splat(1.2),
                snow_weight: 0.0,
            });
            map_lamps.push(LocalLightGpu {
                pos_radius: [lp.x, lp.y - 0.35, lp.z, 13.0],
                color_int: [0.85, 0.98, 0.92, 4.2],
            });
        }
        for sx in [-5.8f32, 5.8] {
            for sz in [-3.4f32, 3.4] {
                map_lamps.push(LocalLightGpu {
                    pos_radius: [sx, 3.6, sz, 9.5],
                    color_int: [0.78, 0.96, 0.88, 2.8],
                });
            }
        }

        renderer
            .weather
            .update_roof_map(&renderer.ctx.queue, &roof_aabbs);
        sync_dirty_voxel_meshes(renderer, destruction);

        Self {
            assets,
            static_boxes,
            static_aabbs,
            roof_aabbs,
            indoor_zones,
            prop_visuals,
            map_lamps,
            bomb_sites: [Vec3::new(18.0, 0.4, -2.0), Vec3::new(-18.0, 0.4, 2.0)],
            spawn_ct: Vec3::new(0.0, 0.1, -24.0),
            spawn_t: Vec3::new(0.0, 0.1, 24.0),
            bot_waypoints: vec![
                Vec3::new(0.0, 0.2, 0.0),
                Vec3::new(15.0, 0.5, -2.0),
                Vec3::new(-15.0, 0.5, 2.0),
                Vec3::new(12.0, 0.2, -16.0),
                Vec3::new(-12.0, 0.2, 16.0),
                Vec3::new(0.0, 0.2, -12.0),
                Vec3::new(0.0, 0.2, 12.0),
            ],
        }
    }

    pub fn is_indoor(&self, pos: Vec3) -> f32 {
        if self.indoor_zones.iter().any(|z| z.contains_point(pos)) {
            1.0
        } else {
            0.0
        }
    }

    pub fn append_world_draws(
        &self,
        destruction: &DestructionSystem,
        world: &HybridPhysicsWorld,
        out: &mut Vec<DrawCmd>,
    ) {
        for sb in &self.static_boxes {
            out.push(DrawCmd {
                mesh_id: self.assets.box_mesh,
                material_id: sb.material_id,
                model: Mat4::from_translation(sb.center) * Mat4::from_scale(sb.half * 2.0),
                tint: sb.tint,
                snow_weight: sb.snow_weight,
                cast_shadow: true,
            });
        }
        for pv in &self.prop_visuals {
            out.push(DrawCmd {
                mesh_id: pv.mesh_id,
                material_id: pv.material_id,
                model: pv.model,
                tint: pv.tint,
                snow_weight: pv.snow_weight,
                cast_shadow: true,
            });
        }
        // Greedy-meshed VoxelWalls (outer ceramic/snow skin + inner brick/concrete core)
        for vw in &destruction.voxel_walls {
            out.push(DrawCmd {
                mesh_id: vw.outer_mesh_id,
                material_id: vw.outer_mat_id,
                model: Mat4::IDENTITY,
                tint: vw.tint,
                snow_weight: vw.snow_weight,
                cast_shadow: true,
            });
            if vw.core_mesh_id != vw.outer_mesh_id {
                out.push(DrawCmd {
                    mesh_id: vw.core_mesh_id,
                    material_id: vw.core_mat_id,
                    model: Mat4::IDENTITY,
                    tint: vw.tint * 0.9,
                    snow_weight: vw.snow_weight * 0.3,
                    cast_shadow: true,
                });
            }
        }
        // Sliced-model FractureProps (intact + detached pieces of original models)
        for fp in &destruction.fracture_props {
            for (mesh_id, mat_id, model, tint, snow_w) in fp.piece_draws(world) {
                out.push(DrawCmd {
                    mesh_id,
                    material_id: mat_id,
                    model,
                    tint,
                    snow_weight: snow_w,
                    cast_shadow: true,
                });
            }
        }
        // Live-destructible ported map batches
        for mb in &destruction.mesh_batches {
            // City batches are submitted by their own chunk LOD ladder; only
            // batches the map does not own are drawn from here.
            if mb.drawn_by_map {
                continue;
            }
            if mb.indices.len() >= 3 {
                out.push(DrawCmd {
                    mesh_id: mb.mesh_id,
                    material_id: mb.material_id,
                    model: Mat4::IDENTITY,
                    tint: mb.tint,
                    snow_weight: mb.snow_weight,
                    cast_shadow: true,
                });
            }
        }
        // Irregular multi-archetype shards & rubble fragments scattered on floor
        for (mat, tint, mat_id, shard_variant) in destruction.debris_transforms(world) {
            out.push(DrawCmd {
                mesh_id: self.assets.shard_meshes[shard_variant % 18],
                material_id: mat_id,
                model: mat,
                tint,
                snow_weight: 0.0,
                cast_shadow: false,
            });
        }
    }
}

pub fn sync_dirty_voxel_meshes(renderer: &mut Renderer, destruction: &mut DestructionSystem) {
    for vw in &mut destruction.voxel_walls {
        if vw.dirty_mesh {
            let (outer, core) = vw.build_greedy_meshes();
            let (ov, oi) = raw_to_verts(outer);
            let (cv, ci) = raw_to_verts(core);
            renderer.replace_raw_mesh(vw.outer_mesh_id, "vw_outer", &ov, &oi);
            renderer.replace_raw_mesh(vw.core_mesh_id, "vw_core", &cv, &ci);
        }
    }
    let mut uploaded = 0usize;
    for mb in &mut destruction.mesh_batches {
        if mb.dirty_mesh {
            let verts: Vec<Vertex> = mb
                .verts
                .iter()
                .map(|v| Vertex {
                    pos: v.pos,
                    normal: v.normal,
                    uv: v.uv,
                    tangent: v.tangent,
                })
                .collect();
            renderer.replace_raw_mesh_ds(
                mb.mesh_id,
                "destruct_batch",
                &verts,
                &mb.indices,
                mb.has_hole,
            );
            mb.dirty_mesh = false;
            uploaded += 1;
            if uploaded >= 4 {
                break;
            }
        }
    }
}

fn raw_to_verts(raw: RawVoxelMesh) -> (Vec<Vertex>, Vec<u32>) {
    let verts: Vec<Vertex> = (0..raw.positions.len())
        .map(|i| Vertex {
            pos: raw.positions[i],
            normal: raw.normals[i],
            uv: raw.uvs[i],
            tangent: raw.tangents[i],
        })
        .collect();
    (verts, raw.indices)
}

#[allow(dead_code)]
fn upload_slices(
    renderer: &mut Renderer,
    slices: &[(CpuMesh, Vec3, Vec3)],
    hp: f32,
) -> Vec<(usize, Vec3, Vec3, f32)> {
    slices
        .iter()
        .map(|(cpu, center, half)| {
            let mesh_id = renderer.add_mesh(GpuMesh::from_cpu(&renderer.ctx.device, "slice", cpu));
            (mesh_id, *center, *half, hp)
        })
        .collect()
}

pub fn load_map_assets_pub(r: &mut Renderer) -> MapAssets {
    load_map_assets(r)
}

fn load_map_assets(r: &mut Renderer) -> MapAssets {
    let dev = &r.ctx.device;
    let queue = &r.ctx.queue;
    let layout = &r.mat_layout;

    let mat_snow = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path("assets/textures/snow_02")),
        Vec3::splat(0.92),
        0.65,
        0.0,
    );
    let mat_concrete = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/textures/anti_slip_concrete",
        )),
        Vec3::splat(0.55),
        0.85,
        0.05,
    );
    let mat_ceramic = PbrMaterial::ceramic_tiles(dev, queue, layout);
    let mat_wood = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/textures/brown_planks_03",
        )),
        Vec3::new(0.55, 0.36, 0.22),
        0.78,
        0.0,
    );
    let mat_brick = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/textures/brick_wall_001",
        )),
        Vec3::new(0.58, 0.35, 0.30),
        0.86,
        0.0,
    );
    let mat_metal = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/textures/blue_metal_plate",
        )),
        Vec3::new(0.45, 0.52, 0.60),
        0.35,
        0.85,
    );
    let mat_glass = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        None,
        Vec3::new(0.6, 0.85, 0.95),
        0.08,
        0.2,
    );
    let mat_gun_dark = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        None,
        Vec3::new(0.16, 0.17, 0.19),
        0.32,
        0.88,
    );
    let mat_tracer = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        None,
        Vec3::new(1.4, 0.9, 0.35),
        0.2,
        0.0,
    );
    let mat_spark_dot = PbrMaterial::spark_glow_dot(dev, queue, layout);
    let mat_hole_concrete = PbrMaterial::bullet_hole_decal(dev, queue, layout, 0);
    let mat_hole_metal = PbrMaterial::bullet_hole_decal(dev, queue, layout, 1);
    let mat_hole_wood = PbrMaterial::bullet_hole_decal(dev, queue, layout, 2);
    let mat_bot_t = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        None,
        Vec3::new(0.75, 0.28, 0.20),
        0.7,
        0.05,
    );
    let mat_bot_ct = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        None,
        Vec3::new(0.20, 0.42, 0.75),
        0.65,
        0.1,
    );

    let box_mesh = GpuMesh::unit_box(dev, Vec2::splat(2.0));
    let sphere_mesh = GpuMesh::unit_sphere(dev, 10, 14);
    let decal_quad_mesh = GpuMesh::unit_quad_xy(dev, false);
    let spark_quad_mesh = GpuMesh::unit_quad_xy(dev, true);
    let fallback_box = || GpuMesh::unit_box(dev, Vec2::ONE);

    let gun_rot = glam::Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2);
    let ak47_mesh = GpuMesh::load_gltf_normalized_rot(
        dev,
        &crate::runtime_paths::asset_path("assets/models/weapons/ak47/ak47.glb"),
        0.88,
        gun_rot,
    )
    .unwrap_or_else(fallback_box);
    let m4a1_mesh = GpuMesh::load_gltf_normalized_rot(
        dev,
        &crate::runtime_paths::asset_path("assets/models/weapons/m4a1/m4a1.glb"),
        0.84,
        gun_rot,
    )
    .unwrap_or_else(fallback_box);
    let sniper_mesh = GpuMesh::load_gltf_normalized_rot(
        dev,
        &crate::runtime_paths::asset_path("assets/models/weapons/sniper/sniper.glb"),
        1.08,
        gun_rot,
    )
    .unwrap_or_else(fallback_box);
    let smg_mesh = GpuMesh::load_gltf_normalized_rot(
        dev,
        &crate::runtime_paths::asset_path("assets/models/weapons/smg/smg.glb"),
        0.72,
        gun_rot,
    )
    .unwrap_or_else(fallback_box);
    let shotgun_mesh = GpuMesh::load_gltf_normalized_rot(
        dev,
        &crate::runtime_paths::asset_path("assets/models/weapons/shotgun/shotgun.glb"),
        0.86,
        gun_rot,
    )
    .unwrap_or_else(fallback_box);
    let pistol_mesh = GpuMesh::load_gltf_normalized_rot(
        dev,
        &crate::runtime_paths::asset_path("assets/models/weapons/pistol/silenced_pistol.glb"),
        0.38,
        gun_rot,
    )
    .unwrap_or_else(fallback_box);
    let knife_mesh = GpuMesh::load_gltf_normalized(
        dev,
        &crate::runtime_paths::asset_path("assets/models/fish_knife/fish_knife.gltf"),
        0.32,
    )
    .unwrap_or_else(fallback_box);
    let frag_mesh = GpuMesh::load_gltf_normalized(
        dev,
        &crate::runtime_paths::asset_path("assets/models/weapons/frag/frag.glb"),
        0.16,
    )
    .unwrap_or_else(fallback_box);
    let smoke_mesh = GpuMesh::load_gltf_normalized(
        dev,
        &crate::runtime_paths::asset_path("assets/models/weapons/smoke/smoke.glb"),
        0.18,
    )
    .unwrap_or_else(fallback_box);
    let flash_mesh = GpuMesh::load_gltf_normalized(
        dev,
        &crate::runtime_paths::asset_path("assets/models/weapons/flash/flash.glb"),
        0.16,
    )
    .unwrap_or_else(fallback_box);
    let c4_mesh = GpuMesh::load_gltf_normalized(
        dev,
        &crate::runtime_paths::asset_path("assets/models/weapons/c4/c4.glb"),
        0.36,
    )
    .unwrap_or_else(fallback_box);
    let lamp_mesh = GpuMesh::load_gltf_normalized(
        dev,
        &crate::runtime_paths::asset_path(
            "assets/models/caged_hanging_light/caged_hanging_light.gltf",
        ),
        0.55,
    )
    .unwrap_or_else(fallback_box);

    let mat_ak47 = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/models/weapons/ak47",
        )),
        Vec3::splat(0.18),
        0.42,
        0.65,
    );
    let mat_m4a1 = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/models/weapons/m4a1",
        )),
        Vec3::splat(0.18),
        0.40,
        0.70,
    );
    let mat_sniper = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/models/weapons/sniper",
        )),
        Vec3::splat(0.18),
        0.38,
        0.72,
    );
    let mat_smg = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/models/weapons/smg",
        )),
        Vec3::splat(0.18),
        0.42,
        0.65,
    );
    let mat_shotgun = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/models/weapons/shotgun",
        )),
        Vec3::splat(0.18),
        0.42,
        0.65,
    );
    let mat_pistol = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/models/weapons/pistol",
        )),
        Vec3::splat(0.18),
        0.35,
        0.78,
    );
    let mat_frag = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/models/weapons/frag",
        )),
        Vec3::splat(0.25),
        0.50,
        0.50,
    );
    let mat_smoke = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/models/weapons/smoke",
        )),
        Vec3::splat(0.35),
        0.48,
        0.55,
    );
    let mat_flash = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/models/weapons/flash",
        )),
        Vec3::splat(0.30),
        0.42,
        0.65,
    );
    let mat_c4 = PbrMaterial::from_dir_or_solid(
        dev,
        queue,
        layout,
        Some(&crate::runtime_paths::asset_path(
            "assets/models/weapons/c4",
        )),
        Vec3::splat(0.35),
        0.50,
        0.45,
    );

    let shard_cpus: [CpuMesh; 18] = std::array::from_fn(|i| {
        let kind = if i < 6 {
            DebrisShapeKind::FlatSlab
        } else if i < 11 {
            DebrisShapeKind::WoodSplinter
        } else {
            DebrisShapeKind::CraggyRubble
        };
        procedural_debris_cpu((i as u32 + 1) * 197, kind)
    });
    let shard_meshes =
        shard_cpus.map(|c| r.add_mesh(GpuMesh::from_cpu(&r.ctx.device, "shard", &c)));

    let ak47_mesh_id = r.add_mesh(ak47_mesh);
    let frag_mesh_id = r.add_mesh(frag_mesh);

    MapAssets {
        box_mesh: r.add_mesh(box_mesh),
        sphere_mesh: r.add_mesh(sphere_mesh),
        ak47_mesh: ak47_mesh_id,
        m4a1_mesh: r.add_mesh(m4a1_mesh),
        sniper_mesh: r.add_mesh(sniper_mesh),
        smg_mesh: r.add_mesh(smg_mesh),
        shotgun_mesh: r.add_mesh(shotgun_mesh),
        pistol_mesh: r.add_mesh(pistol_mesh),
        knife_mesh: r.add_mesh(knife_mesh),
        frag_mesh: frag_mesh_id,
        smoke_mesh: r.add_mesh(smoke_mesh),
        flash_mesh: r.add_mesh(flash_mesh),
        c4_mesh: r.add_mesh(c4_mesh),
        lamp_mesh: r.add_mesh(lamp_mesh),
        decal_quad_mesh: r.add_mesh(decal_quad_mesh),
        spark_quad_mesh: r.add_mesh(spark_quad_mesh),
        shard_meshes,
        mat_snow: r.add_material(mat_snow),
        mat_concrete: r.add_material(mat_concrete),
        mat_ceramic: r.add_material(mat_ceramic),
        mat_wood: r.add_material(mat_wood),
        mat_brick: r.add_material(mat_brick),
        mat_metal: r.add_material(mat_metal),
        mat_glass: r.add_material(mat_glass),
        mat_gun_dark: r.add_material(mat_gun_dark),
        mat_ak47: r.add_material(mat_ak47),
        mat_m4a1: r.add_material(mat_m4a1),
        mat_sniper: r.add_material(mat_sniper),
        mat_smg: r.add_material(mat_smg),
        mat_shotgun: r.add_material(mat_shotgun),
        mat_pistol: r.add_material(mat_pistol),
        mat_frag: r.add_material(mat_frag),
        mat_smoke: r.add_material(mat_smoke),
        mat_flash: r.add_material(mat_flash),
        mat_c4: r.add_material(mat_c4),
        mat_tracer: r.add_material(mat_tracer),
        mat_spark_dot: r.add_material(mat_spark_dot),
        mat_hole_concrete: r.add_material(mat_hole_concrete),
        mat_hole_metal: r.add_material(mat_hole_metal),
        mat_hole_wood: r.add_material(mat_hole_wood),
        mat_bot_t: r.add_material(mat_bot_t),
        mat_bot_ct: r.add_material(mat_bot_ct),
    }
}
