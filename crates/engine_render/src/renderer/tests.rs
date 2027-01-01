use super::RenderPath;

#[test]
fn default_render_path_is_hdr_pbr() {
    assert_eq!(RenderPath::default(), RenderPath::HdrPbr);
}

#[test]
fn both_render_path_variants_construct() {
    let paths = [RenderPath::HdrPbr, RenderPath::FlatEditor];
    assert_ne!(paths[0], paths[1]);
}
