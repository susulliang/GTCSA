//! Headless import probe for the Chongqing source samples.
//!
//! Loads GLBs through the engine's own CPU importer
//! (`engine_render::GpuMesh::load_gltf_cpu`) and runs the real LOD generator
//! (`engine_render::simplify_cpu_mesh`) at the shipped cluster resolutions, so a
//! sample is verified against the exact code the runtime uses — not against a
//! re-implementation.
//!
//! Build and run (from this directory; the workspace root stays untouched):
//!
//! ```text
//! cargo run --release -- <target_extent_m> <glb>...
//! cargo run --release -- 0.9 ../../models/exterior_aircon_unit/exterior_aircon_unit.glb
//! ```
//!
//! `map_sources/chongqing/tools/validate_samples.py --probe <binary>` calls this
//! once per sample and records the output in `sample_validation.json`.

use std::path::Path;

fn main() {
    let mut args = std::env::args().skip(1);
    let extent: f32 = args
        .next()
        .expect("usage: engine_probe <target_extent_m> <glb>...")
        .parse()
        .expect("target extent must be a float");
    let mut failures = 0usize;
    for path in args {
        match engine_render::GpuMesh::load_gltf_cpu(Path::new(&path), extent) {
            Some(cpu) => {
                let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
                for v in &cpu.verts {
                    for axis in 0..3 {
                        min[axis] = min[axis].min(v.pos[axis]);
                        max[axis] = max[axis].max(v.pos[axis]);
                    }
                }
                let lod1 = engine_render::simplify_cpu_mesh(&cpu, engine_render::LOD1_DIVISIONS);
                let lod2 = engine_render::simplify_cpu_mesh(&cpu, engine_render::LOD2_DIVISIONS);
                println!(
                    "OK|{path}|verts={}|tris={}|lod1_tris={}|lod2_tris={}|extent_m={:.3},{:.3},{:.3}",
                    cpu.verts.len(),
                    cpu.indices.len() / 3,
                    lod1.indices.len() / 3,
                    lod2.indices.len() / 3,
                    max[0] - min[0],
                    max[1] - min[1],
                    max[2] - min[2]
                );
            }
            None => {
                eprintln!("FAIL|{path}|engine importer returned None");
                failures += 1;
            }
        }
    }
    if failures > 0 {
        std::process::exit(1);
    }
}
