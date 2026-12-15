pub mod context;
pub mod culling;
pub mod fx;
pub mod gi;
pub mod hud;
pub mod lod;
pub mod material;
pub mod mesh;
pub mod minimap;
pub mod post;
pub mod quality;
pub mod renderer;
pub mod shadow;
pub mod streaming;
pub mod text;
pub mod volumetrics;
pub mod weather;

pub use context::{ContextOptions, PresentModePreference, RenderContext};
pub use culling::{
    BUILDING_MAX_DIST, CHUNK_HLOD_DIST, DistanceTier, DrawVisibility, Frustum, InstanceDedup,
    MEDIUM_PROP_MAX_DIST, SMALL_PROP_MAX_DIST, casts_shadow_in_cascade, distance_allows,
    resolve_world_draw,
};
pub use fx::{FrameFx, LaserSight, SpotLight, ViewMode};
pub use gi::LocalLightGpu;
pub use hud::{Hud2d, HudVertex, UiAnchor, UiLayout, UiRect};
pub use lod::{
    CHUNK_SIZE_M, LOD1_DIVISIONS, LOD2_DIVISIONS, LodGroup, LodRegistry, ResolvedLod,
    simplify_cpu_mesh,
};
pub use material::{MaterialTextures, PbrMaterial, ProceduralSurface};
pub use mesh::{
    BOX_EDGE_BEVEL, CpuMesh, DebrisShapeKind, GpuMesh, Vertex, fracture_cpu_mesh,
    irregular_shard_cpu, procedural_debris_cpu, rounded_box_normal,
};
pub use minimap::{
    MINIMAP_VERTEX_BUDGET, MinimapBounds, MinimapBuilding, MinimapData, MinimapDistrict,
    MinimapIcon, MinimapIconKind, MinimapLane, MinimapMarker, MinimapMarkerKind, MinimapPose,
    MinimapProjection, MinimapRenderer, MinimapRoad, MinimapRoadClass, MinimapStats, MinimapStyle,
    MinimapView,
};
pub use quality::{QualityChange, QualityPreset, QualitySettings};
pub use renderer::{
    CameraParams, DrawCmd, FrameParams, FrameStats, GpuInstanceData, INITIAL_INSTANCE_CAPACITY,
    InstanceBuffer, RenderPath, Renderer,
};
pub use streaming::{
    EVICT_RADIUS, HIGH_RES_RADIUS, HIGH_RES_SIZE, HIGH_RES_SIZE_PERFORMANCE, LOW_MIP_SIZE,
    MAX_UPLOADS_PER_FRAME, ResidencyState, TextureResidency,
};
pub use text::{
    ATLAS_BYTES as HUD_ATLAS_BYTES, ATLAS_HEIGHT as HUD_ATLAS_HEIGHT,
    ATLAS_WIDTH as HUD_ATLAS_WIDTH, FontStack,
};
pub use weather::WeatherMode;
