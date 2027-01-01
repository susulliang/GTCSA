// v0.3.1 shader chunk: clearcoat lobe (prefix `cc_`).
// Owner: WS-P1D. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.

/// Clearcoat weight derived from the per-instance tint/flags. Neutral stub
/// returns 0.0.
fn cc_weight(tint: vec4<f32>) -> f32 {
    return 0.0;
}
