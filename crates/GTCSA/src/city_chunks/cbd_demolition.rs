//! Demolition policy for the Chongqing Jiefangbei CBD facades.
//!
//! The slice is meshed from parcel rows plus texture families that are rebuilt
//! in parallel with gameplay work, so nothing here names a building instance or
//! a parcel id. A policy is resolved from the material ID a batch already
//! carries — the facade family directory for parcel shells, the texture family
//! for the landmark prop draws — and handed to
//! `engine_physics::mesh_destruction::DestructibleBatch` at registration time.
//!
//! The surface families the CBD is built from:
//!
//! | family | material | behaviour |
//! | --- | --- | --- |
//! | `cq_glass_tower_blue`, `cq_glass_tower_ribbon` | glass curtain wall | a pane pops on the first burst and falls as slabs |
//! | `cq_glass_tower_teal`, `cq_glass_tower_bronze` | blue-green / gold-bronze curtain wall framing 解放碑 | same glass failure, tuned per tint |
//! | `cq_stone_tower_dark`, `cq_stone_department`, `cq_fin_tower`, podium band | stone cladding | panels spall, then the wall opens |
//! | `cq_board_concrete`, `cq_panel_midrise` | board/tile concrete | craters and rubble, breaches under sustained fire |
//! | `cq_podium_facets` | faceted retail glass podium | facets pop like curtain panes |
//! | `cq_led_*` | LED media wall | bursts on the first round into lit shards |
//!
//! The street pass adds four surface rows, all of them families already in the
//! registry:
//!
//! | family | surface | behaviour |
//! | --- | --- | --- |
//! | `cq_painted_metal` | dark cast-iron chandelier lamp post, arms, finial | dents, sparks, then tears |
//! | `cq_lamp_enamel` | bell-shaped lamp shades | glass: the shade pops and falls |
//! | `cq_monument_granite` | 2.2 x 1.4 m paving slabs | chips and breaches |
//! | `cq_plaza_granite` | lamp plinths, planter walls | chips and breaches |
//!
//! Every textured landmark draw resolves through [`for_prop_texture`], so the
//! plaza, trees, lamps, storefronts and monument parts use the same live mesh
//! destruction path as the building shells.
//!
//! Every massing shell is a single surface, so each policy declares
//! `thin_shell`: the engine's thickness probe has no back face to measure on a
//! facade quad and would otherwise classify the wall as solid. The prop surfaces
//! (columns, dome, spike) are of the same one-sided kind, so they keep the
//! declaration and the same hollow-shell limitation: a breach opens the visible
//! skin, it never simulates the volume behind it.

use engine_core::{MaterialKind, SurfaceDamageStyle};
use engine_physics::mesh_destruction::DemolitionProfile;

/// One facade family's failure behaviour plus the label the registration log
/// reports, so a capture can say which families joined destruction.
#[derive(Clone, Copy, Debug)]
pub struct CbdDemolition {
    pub profile: DemolitionProfile,
    pub label: &'static str,
}

/// Builds a policy from a material baseline, overriding only the failure style,
/// toughness and the accumulated damage (per 18 cm spot) that opens the surface.
fn tuned(
    label: &'static str,
    kind: MaterialKind,
    style: SurfaceDamageStyle,
    strength: f32,
    threshold: f32,
) -> CbdDemolition {
    let mut props = kind.props();
    props.style = style;
    props.strength = strength;
    // Facades are dressing on a massing shell, never the bullet-blocking core:
    // once the surface opens the round keeps its energy.
    props.destructible = true;
    // Readable spall radius. The engine skips mesh deformation for small-arms
    // rounds (0.11 m gate) because ported wall meshes get a parallax decal
    // instead; a massing facade has no authored detail under the decal, so its
    // policy demands a crater it can actually show.
    let effect_radius = match style {
        SurfaceDamageStyle::Shatter => 0.0,
        SurfaceDamageStyle::Crumble => 0.40,
        SurfaceDamageStyle::ChipAndBreach => 0.44,
        SurfaceDamageStyle::DentAndSpark => 0.30,
        SurfaceDamageStyle::Splinter => 0.34,
        SurfaceDamageStyle::Organic => 0.26,
    };
    CbdDemolition {
        profile: DemolitionProfile::from_material(kind)
            .with_props(props)
            .with_threshold(threshold)
            .with_effect_radius(effect_radius)
            .with_sustain_widening()
            .thin_shell(),
        label,
    }
}

/// Curtain-wall glazing: one burst opens a pane.
fn curtain_glass(label: &'static str, strength: f32, threshold: f32) -> CbdDemolition {
    tuned(
        label,
        MaterialKind::Glass,
        SurfaceDamageStyle::Shatter,
        strength,
        threshold,
    )
}

/// Policy for a facade family directory (`geography_cq::FACADE_FAMILIES`).
///
/// The library is keyed by building type (see `geography_cq::BuildingType`), so
/// each arm below is one facade type, not one parcel or one building. Unknown
/// families fall back to the concrete baseline; `every_cbd_family_is_
/// registered` keeps that fallback from silently swallowing a new family.
pub fn for_facade_family(family: &str) -> CbdDemolition {
    match family {
        // Reflective blue-glass curtain wall (WFC / 英利 class).
        "cq_glass_tower_blue" => curtain_glass("glass_curtain", 0.16, 6.0),
        // Ribbon-window office or hotel slab: more mullion over the glazing.
        "cq_glass_tower_ribbon" => curtain_glass("glass_ribbon", 0.20, 9.0),
        // Granite-pier tower with horizontal glazing (WTC / 新华 class).
        "cq_stone_tower_dark" => tuned(
            "stone_cladding",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.78,
            48.0,
        ),
        // Stone-clad department store / 1990s CBD block.
        "cq_stone_department" => tuned(
            "stone_cladding_dept",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.70,
            52.0,
        ),
        // Stone-fin tower (金渝 / 复星 class).
        "cq_fin_tower" => tuned(
            "stone_cladding_fin",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.85,
            60.0,
        ),
        // Board-formed concrete service block or shear core.
        "cq_board_concrete" => tuned(
            "concrete_board",
            MaterialKind::Concrete,
            SurfaceDamageStyle::Crumble,
            0.90,
            50.0,
        ),
        // Grey panel mid-rise with punched windows.
        "cq_panel_midrise" => tuned(
            "concrete_panel",
            MaterialKind::Concrete,
            SurfaceDamageStyle::Crumble,
            0.95,
            55.0,
        ),
        // Slot 7 is the same 4.2 m retail band the podium batches carry.
        "cq_podium_frontage" => for_podium(),
        // Blue-green curtain wall on the monument's west side (英利 / 新华
        // class): the same glazing as the blue towers, one tone cooler.
        "cq_glass_tower_teal" => curtain_glass("glass_curtain_teal", 0.17, 7.0),
        // Gold/bronze 时代广场 glass east of the monument: a slightly deeper
        // pane than the blue curtain wall, so one round still opens it.
        "cq_glass_tower_bronze" => curtain_glass("glass_curtain_bronze", 0.19, 9.0),
        // The colourful faceted retail podium: glass facets in a metal frame,
        // so a burst pops a facet and the frame stays.
        "cq_podium_facets" => curtain_glass("podium_facet_glass", 0.21, 12.0),
        _ => tuned(
            "concrete_default",
            MaterialKind::Concrete,
            SurfaceDamageStyle::Crumble,
            0.95,
            55.0,
        ),
    }
}

/// Policy for the 4.2 m podium band that rings every parcel at grade: dark
/// stone cladding panels over the storefronts the player stands next to.
pub fn for_podium() -> CbdDemolition {
    tuned(
        "podium_stone_cladding",
        MaterialKind::Stone,
        SurfaceDamageStyle::ChipAndBreach,
        0.62,
        44.0,
    )
}

/// Policy for the Ming-Qing city wall (v0.2.9).
///
/// The wall is 8 m thick rammed stone, not a 20 cm facade skin, so it needs a
/// far higher sustained-damage threshold: a short burst chips the face, a
/// magazine of sustained fire is what opens a breach. It stays `thin_shell`
/// because the meshed faces are still one-sided quads; a breach opens the
/// visible skin and rebuilds the batch collider, exactly like a CBD facade.
pub fn for_city_wall() -> CbdDemolition {
    tuned(
        "city_wall_stone",
        MaterialKind::Stone,
        SurfaceDamageStyle::ChipAndBreach,
        2.40,
        210.0,
    )
}

/// Policy for a closed gate's timber door (v0.2.9).
///
/// The door is the one part of a closed gate that must give way: lacquered
/// timber planks splinter, and the batch collider rebuilds from the carved
/// triangles, so the passage opens when the door is breached.
pub fn for_gate_door() -> CbdDemolition {
    tuned(
        "gate_timber_door",
        MaterialKind::Wood,
        SurfaceDamageStyle::Splinter,
        0.32,
        16.0,
    )
}

/// Policy for the shop kit's hard surfaces (v0.2.12).
///
/// Only the roller shutter, its housing and the kick plate declare destruction:
/// galvanised steel dents and tears under a short burst, while glazing, tenant
/// boards, awnings and interior cards stay registered dressing. This is the arm
/// that keeps a shop surface from falling through to `concrete_default`.
pub fn for_shop_hard_panel() -> CbdDemolition {
    tuned(
        "shop_hard_panel",
        MaterialKind::Metal,
        SurfaceDamageStyle::DentAndSpark,
        0.52,
        22.0,
    )
}

/// Policy for a landmark prop draw, keyed by its texture family.
///
/// The media walls are live-destructible dressing, and so are the surfaces the
/// monument-area and street-furniture passes re-materialised: the plaza's
/// anodized metal columns, the paving slabs, the chandelier lamp posts and bell
/// shades, the copper dome and the slim spike. Every other prop keeps its
/// authored look.
pub fn for_prop_texture(family: &str) -> Option<CbdDemolition> {
    // v0.3.1 ground families (`../../../textures/ground/<set>`) are the plaza /
    // street paving props emitted by the ground overhaul. They chip and breach
    // like plaza granite so every landmark model stays live-destructible.
    if family.starts_with(crate::city_chunks::archetypes::GROUND_FAMILY_PREFIX) {
        return Some(tuned(
            "ground_paving",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.72,
            46.0,
        ));
    }
    // Board-formed concrete props (planter walls, kerb blocks) reuse the
    // facade policy so every prop family the landmark pass draws resolves.
    if family == "cq_board_concrete" {
        return Some(tuned(
            "concrete_board",
            MaterialKind::Concrete,
            SurfaceDamageStyle::Crumble,
            0.90,
            50.0,
        ));
    }
    if family.starts_with("cq_led_") {
        // LED media wall: a diode sheet over the podium face. It bursts on the
        // first round and falls as lit slabs, so it reads as glass with a
        // hotter, bluer debris tint.
        return Some(tuned(
            "led_media_wall",
            MaterialKind::LedScreen,
            SurfaceDamageStyle::Shatter,
            0.22,
            5.0,
        ));
    }
    match family {
        // Curtain glass, shopfront panels and the mall shell shatter together.
        "cq_apple_glass" => Some(curtain_glass("glass_storefront", 0.20, 8.0)),
        // Stone, granite and terracotta dressing chip and breach under a short
        // sustained burst; these are surface meshes, not structural cores. The
        // lamp plinths and planter walls are plaza granite, so a shot into the
        // square chips stone instead of leaving a decal.
        "cq_plaza_granite" => Some(tuned(
            "plaza_stone",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.72,
            48.0,
        )),
        // v0.2.8 cast-stone tree planters: smaller, thinner walls than the
        // paving, so a short burst opens a planter and spills its soil.
        "cq_planter_stone" => Some(tuned(
            "planter_stone",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.58,
            30.0,
        )),
        "cq_monument_stone" => Some(tuned(
            "monument_stone",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.76,
            48.0,
        )),
        "cq_monument_band" => Some(tuned(
            "monument_band",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.68,
            42.0,
        )),
        "cq_monument_granite" => Some(tuned(
            "granite_stone",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.78,
            52.0,
        )),
        "cq_plaza_terracotta" => Some(tuned(
            "plaza_terracotta",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.64,
            42.0,
        )),
        "cq_red_band" => Some(tuned(
            "stone_cladding_red",
            MaterialKind::Stone,
            SurfaceDamageStyle::ChipAndBreach,
            0.72,
            48.0,
        )),
        // Metal rails, crowns, columns and lamp hardware dent first, then tear.
        "cq_apple_metal" => Some(tuned(
            "landmark_metal",
            MaterialKind::Metal,
            SurfaceDamageStyle::DentAndSpark,
            0.62,
            28.0,
        )),
        "cq_metal_column" => Some(tuned(
            "metal_column",
            MaterialKind::Metal,
            SurfaceDamageStyle::DentAndSpark,
            0.55,
            24.0,
        )),
        // Dark cast iron of the chandelier lamp posts (and the facade crowns,
        // which share the painted-metal family): dents and sparks first, then
        // the post tears open.
        "cq_painted_metal" => Some(tuned(
            "painted_metal",
            MaterialKind::Metal,
            SurfaceDamageStyle::DentAndSpark,
            0.62,
            28.0,
        )),
        "cq_monument_dome" => Some(tuned(
            "monument_dome",
            MaterialKind::Metal,
            SurfaceDamageStyle::ChipAndBreach,
            0.72,
            40.0,
        )),
        "cq_monument_spike" => Some(tuned(
            "monument_spike",
            MaterialKind::Metal,
            SurfaceDamageStyle::DentAndSpark,
            0.30,
            14.0,
        )),
        // Enamel dials and the bell shades of the chandelier lamps: thin glass,
        // so the first round pops the shade and the shards fall.
        "cq_lamp_enamel" => Some(curtain_glass("lamp_shade_glass", 0.20, 8.0)),
        // Landscaping takes localized organic/splinter damage without treating
        // the plaza ground itself as destructible geometry.
        "cq_plaza_hedge" => Some(tuned(
            "hedge",
            MaterialKind::Wood,
            SurfaceDamageStyle::Organic,
            0.48,
            22.0,
        )),
        "cq_tree_bark" => Some(tuned(
            "tree_bark",
            MaterialKind::Wood,
            SurfaceDamageStyle::Splinter,
            0.52,
            28.0,
        )),
        "cq_tree_foliage" => Some(tuned(
            "tree_foliage",
            MaterialKind::Wood,
            SurfaceDamageStyle::Organic,
            0.42,
            18.0,
        )),
        // The 法桐 canopy uses the broader-leaf family; same organic carve,
        // slightly softer so one burst tears a readable hole.
        "cq_tree_foliage_broad" => Some(tuned(
            "tree_foliage_broad",
            MaterialKind::Wood,
            SurfaceDamageStyle::Organic,
            0.40,
            16.0,
        )),
        // v0.2.12 paper-leaf cards and creeping hedge sprigs. The cutout sheet is
        // one family for every species, and the organic carve keeps a burst to a
        // local hole in the cards: leaf geometry is never a structural shell and
        // never blocks a route.
        "cq_leaf_atlas" => Some(tuned(
            "tree_leaf_cards",
            MaterialKind::Wood,
            SurfaceDamageStyle::Organic,
            0.38,
            15.0,
        )),
        "cq_hero_times_square"
        | "cq_hero_eagle_fortune"
        | "cq_hero_rolex_mall"
        | "cq_hero_chongbai" => Some(tuned(
            "hero_cbd_facade",
            MaterialKind::Concrete,
            SurfaceDamageStyle::ChipAndBreach,
            0.55,
            24.0,
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city_chunks::geography_cq::FACADE_FAMILIES;

    #[test]
    fn every_cbd_family_is_registered() {
        // A new family must be classified deliberately instead of inheriting the
        // concrete fallback, because the fallback is a gameplay decision.
        for family in FACADE_FAMILIES {
            let policy = for_facade_family(family);
            assert_ne!(
                policy.label, "concrete_default",
                "facade family {family} has no demolition policy"
            );
        }
    }

    #[test]
    fn a_rifle_burst_opens_a_gold_route_shop_hard_panel() {
        use crate::city_chunks::{cq_shopfronts, cq_street_document};
        use engine_physics::{BatchVert, DestructibleBatch, HybridPhysicsWorld};
        use glam::Vec3;

        let document = cq_street_document().expect("packaged streets_v012.json");
        let plan = cq_shopfronts::plan_shopfronts(document, &cq_shopfronts::ShopOptions::default());
        let panel = plan
            .batches
            .iter()
            .find(|batch| batch.surface.policy().destruction.is_some())
            .expect("gold-route shop has no destructible hard panel");
        let policy = for_shop_hard_panel();
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let verts = panel
            .mesh
            .verts
            .iter()
            .map(|v| BatchVert {
                pos: v.pos,
                normal: v.normal,
                uv: v.uv,
                tangent: v.tangent,
            })
            .collect();
        let mut batch = DestructibleBatch::new_with_profile(
            &mut world,
            0,
            policy.profile,
            0,
            0,
            Vec3::ONE,
            0.0,
            verts,
            panel.mesh.indices.clone(),
        );
        batch.drawn_by_map = false;
        world.step();
        let (target, normal) = panel
            .mesh
            .verts
            .iter()
            .map(|v| (Vec3::from(v.pos), Vec3::from(v.normal)))
            .find(|(_, n)| n.y.abs() < 0.3 && n.x.abs() + n.z.abs() > 0.5)
            .expect("the shop hard panel has no vertical face");
        for _ in 0..12 {
            let result = batch.apply_impact(&world, target, normal, -normal, 0.065, 12.5, 2.6);
            batch.rebuild_collider(&mut world);
            world.step();
            if result.breached || batch.has_hole {
                return;
            }
        }
        panic!("the shop hard panel never opened under a rifle burst");
    }

    /// v0.2.14 gunship calibres against the registered CBD surfaces.
    ///
    /// The batch mesh is the real gold-route shop panel the map draws, paired
    /// with the real [`DemolitionProfile`] each surface family registers: no
    /// synthetic slab and no mock damage function.
    #[test]
    fn gunship_calibres_open_the_registered_cbd_surfaces() {
        use crate::city_chunks::{cq_shopfronts, cq_street_document};
        use crate::gunship::GunshipWeapon;
        use engine_physics::{BatchVert, DestructibleBatch, HybridPhysicsWorld};
        use glam::Vec3;

        let document = cq_street_document().expect("packaged streets_v012.json");
        let plan = cq_shopfronts::plan_shopfronts(document, &cq_shopfronts::ShopOptions::default());
        let panel = plan
            .batches
            .iter()
            .find(|batch| batch.surface.policy().destruction.is_some())
            .expect("gold-route shop has no destructible hard panel");
        let verts: Vec<BatchVert> = panel
            .mesh
            .verts
            .iter()
            .map(|v| BatchVert {
                pos: v.pos,
                normal: v.normal,
                uv: v.uv,
                tangent: v.tangent,
            })
            .collect();
        let indices = panel.mesh.indices.clone();
        let (target, normal) = panel
            .mesh
            .verts
            .iter()
            .map(|v| (Vec3::from(v.pos), Vec3::from(v.normal)))
            .find(|(_, n)| n.y.abs() < 0.3 && n.x.abs() + n.z.abs() > 0.5)
            .expect("the shop hard panel has no vertical face");

        let fired = |weapon: GunshipWeapon, policy: CbdDemolition| -> bool {
            let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
            let mut batch = DestructibleBatch::new_with_profile(
                &mut world,
                0,
                policy.profile,
                0,
                0,
                Vec3::ONE,
                0.0,
                verts.clone(),
                indices.clone(),
            );
            batch.drawn_by_map = false;
            world.step();
            let result = batch.apply_impact(
                &world,
                target,
                normal,
                -normal,
                weapon.carve_radius(),
                weapon.struct_damage(),
                weapon.pen_energy(),
            );
            batch.rebuild_collider(&mut world);
            world.step();
            result.breached || batch.has_hole
        };

        // 7.62 chips and carves: one round must not open the stone cladding.
        assert!(
            !fired(
                GunshipWeapon::Rifle762,
                for_facade_family("cq_stone_tower_dark")
            ),
            "a single 7.62 round opened stone cladding"
        );
        // 20 mm opens shop steel, stone cladding and podium/plaza stone...
        assert!(
            fired(GunshipWeapon::Cannon20, for_shop_hard_panel()),
            "20 mm did not open the shop hard panel"
        );
        assert!(
            fired(
                GunshipWeapon::Cannon20,
                for_facade_family("cq_stone_tower_dark")
            ),
            "20 mm did not open stone cladding"
        );
        assert!(
            fired(
                GunshipWeapon::Cannon20,
                for_prop_texture("cq_plaza_granite").expect("plaza granite")
            ),
            "20 mm did not open podium/plaza stone"
        );
        // ...40 mm clears the denser fin-tower cladding...
        assert!(
            fired(GunshipWeapon::Bofors40, for_facade_family("cq_fin_tower")),
            "40 mm did not open the fin-tower stone"
        );
        // ...while 20 mm and 40 mm direct rounds stay under the 210 wall
        // threshold, and only 105 mm breaches the walled-city stone.
        assert!(
            !fired(GunshipWeapon::Cannon20, for_city_wall()),
            "20 mm breached the walled-city stone"
        );
        assert!(
            !fired(GunshipWeapon::Bofors40, for_city_wall()),
            "40 mm breached the walled-city stone"
        );
        assert!(
            fired(GunshipWeapon::Howitzer105, for_city_wall()),
            "105 mm did not breach the walled-city stone"
        );
    }

    #[test]
    fn a_rifle_burst_still_opens_the_city_wall_and_gate_door() {
        use engine_physics::{BatchVert, DestructibleBatch, HybridPhysicsWorld};
        use glam::{Vec2, Vec3};

        fn burst_opens(policy: CbdDemolition, hits: usize) -> bool {
            let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
            let verts = [
                (-3.0, 0.0, 0.0),
                (3.0, 0.0, 0.0),
                (3.0, 4.0, 0.0),
                (-3.0, 4.0, 0.0),
            ]
            .into_iter()
            .map(|(x, y, z)| BatchVert {
                pos: [x, y, z],
                normal: [0.0, 0.0, 1.0],
                uv: Vec2::new(x * 0.1, y * 0.1).to_array(),
                tangent: [1.0, 0.0, 0.0, 1.0],
            })
            .collect();
            let mut batch = DestructibleBatch::new_with_profile(
                &mut world,
                0,
                policy.profile,
                0,
                0,
                Vec3::ONE,
                0.0,
                verts,
                vec![0_u32, 1, 2, 0, 2, 3],
            );
            batch.drawn_by_map = false;
            world.step();
            let target = Vec3::new(0.0, 2.0, 0.0);
            let normal = Vec3::Z;
            for _ in 0..hits {
                let result = batch.apply_impact(&world, target, normal, -normal, 0.065, 12.5, 2.6);
                batch.rebuild_collider(&mut world);
                world.step();
                if result.breached || batch.has_hole {
                    return true;
                }
            }
            false
        }

        assert!(
            burst_opens(for_city_wall(), 30),
            "a magazine no longer opens the Ming-Qing wall"
        );
        assert!(
            burst_opens(for_gate_door(), 4),
            "a short burst no longer opens the gate door"
        );
    }

    #[test]
    fn v028_foliage_hard_props_are_live() {
        use crate::city_chunks::foliage_cq;

        // The cast-stone planter is a hard prop: stone spall, not a decal.
        let planter = for_prop_texture("cq_planter_stone").expect("planter stone");
        assert_eq!(planter.label, "planter_stone");
        assert_eq!(planter.profile.props.kind, MaterialKind::Stone);
        assert!(planter.profile.props.destructible);
        assert!(
            planter.profile.breach_threshold > 12.5,
            "a planter must not open on one rifle round"
        );
        // The broadleaf canopy joins the same organic carve path as the other
        // species; foliage stays a soft target, never a structural shell.
        let broad = for_prop_texture("cq_tree_foliage_broad").expect("broadleaf canopy");
        assert_eq!(broad.profile.props.kind, MaterialKind::Wood);
        assert_eq!(broad.profile.props.style, SurfaceDamageStyle::Organic);

        // Every family the foliage pass emits resolves through the registry.
        for prop in foliage_cq::plaza_foliage(foliage_cq::plaza_deck()) {
            let family = prop.texture.expect("foliage prop has no texture family");
            assert!(
                for_prop_texture(family).is_some(),
                "{family} is drawn by the foliage pass but not live-destructible"
            );
        }
    }

    #[test]
    fn a_rifle_burst_opens_a_tree_planter() {
        use crate::city_chunks::foliage_cq;
        use engine_physics::{BatchVert, DestructibleBatch, HybridPhysicsWorld};
        use glam::Vec3;

        let prop = foliage_cq::plaza_foliage(foliage_cq::plaza_deck())
            .into_iter()
            .find(|prop| prop.texture == Some("cq_planter_stone"))
            .expect("planter mesh");
        let policy = for_prop_texture("cq_planter_stone").expect("planter policy");
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let verts = prop
            .mesh
            .verts
            .iter()
            .map(|v| BatchVert {
                pos: v.pos,
                normal: v.normal,
                uv: v.uv,
                tangent: v.tangent,
            })
            .collect();
        let mut batch = DestructibleBatch::new_with_profile(
            &mut world,
            0,
            policy.profile,
            0,
            0,
            prop.tint,
            0.0,
            verts,
            prop.mesh.indices.clone(),
        );
        batch.drawn_by_map = false;
        world.step();
        let (target, normal) = prop
            .mesh
            .verts
            .iter()
            .map(|v| (Vec3::from(v.pos), Vec3::from(v.normal)))
            .find(|(_, n)| n.y.abs() < 0.3 && n.x.abs() + n.z.abs() > 0.5)
            .expect("the planter has no side face");
        for _ in 0..12 {
            let res = batch.apply_impact(&world, target, normal, -normal, 0.065, 12.5, 2.6);
            batch.rebuild_collider(&mut world);
            world.step();
            if res.breached || batch.has_hole {
                return;
            }
        }
        panic!("the tree planter never opened under a rifle burst");
    }

    #[test]
    fn glass_and_led_open_on_the_first_burst() {
        for family in [
            "cq_glass_tower_blue",
            "cq_glass_tower_ribbon",
            "cq_glass_tower_teal",
            "cq_glass_tower_bronze",
            "cq_podium_facets",
        ] {
            let policy = for_facade_family(family);
            assert_eq!(policy.profile.props.style, SurfaceDamageStyle::Shatter);
            // One AK round accumulates 12.5 + penetration bonus in one spot.
            assert!(
                policy.profile.breach_threshold <= 12.5,
                "{family} needs more than one rifle round"
            );
        }
        let led = for_prop_texture("cq_led_cyan").expect("media walls are live");
        assert_eq!(led.profile.props.kind, MaterialKind::LedScreen);
        assert!(led.profile.props.style == SurfaceDamageStyle::Shatter);
        assert!(led.profile.breach_threshold <= 12.5);
    }

    #[test]
    fn monument_area_surfaces_join_demolition_by_material_id() {
        // Monument metals and the plaza colonnade resolve through the same
        // material-keyed registry as the building shells.
        for (family, label) in [
            ("cq_metal_column", "metal_column"),
            ("cq_monument_dome", "monument_dome"),
            ("cq_monument_spike", "monument_spike"),
        ] {
            let policy = for_prop_texture(family)
                .unwrap_or_else(|| panic!("{family} is not live-destructible"));
            assert_eq!(policy.label, label);
            assert_eq!(policy.profile.props.kind, MaterialKind::Metal);
            assert!(policy.profile.props.destructible);
            assert!(
                policy.profile.thin_shell,
                "{family} keeps the hollow-shell limitation"
            );
            assert!(
                policy.profile.breach_threshold > 12.5,
                "{family} must not open on a single rifle round"
            );
        }
        // The dome is tougher than the column, and the spike is the lightest.
        let dome = for_prop_texture("cq_monument_dome").expect("dome");
        let spike = for_prop_texture("cq_monument_spike").expect("spike");
        let column = for_prop_texture("cq_metal_column").expect("column");
        assert!(dome.profile.breach_threshold > column.profile.breach_threshold);
        assert!(column.profile.breach_threshold > spike.profile.breach_threshold);
        assert!(for_prop_texture("cq_monument_stone").is_some());
        assert!(for_prop_texture("cq_monument_band").is_some());
        assert!(for_prop_texture("cq_lamp_enamel").is_some());
    }

    /// A real rifle burst into the real prop geometry opens the new surfaces.
    ///
    /// Each batch is built from the mesh the map actually draws (the plaza
    /// colonnade, the copper dome, the spike) with the policy
    /// [`for_prop_texture`] hands the physics world, and is shot with the AK-47
    /// round the ballistics system fires: 12.5 structural damage, 2.6
    /// penetration, 0.065 m carve radius.
    #[test]
    fn a_rifle_burst_breaks_the_new_monument_surfaces() {
        use crate::city_chunks::geography_cq::landmark_props;
        use engine_physics::{BatchVert, DestructibleBatch, HybridPhysicsWorld};
        use glam::Vec3;

        let props = landmark_props();
        // Rounds fired before the surface opens, or `None` if it never does.
        let rounds_to_open = |family: &str| -> Option<usize> {
            let prop = props
                .iter()
                .find(|prop| prop.texture == Some(family))
                .unwrap_or_else(|| panic!("no prop draws {family}"));
            let policy = for_prop_texture(family).expect("registered surface");
            let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
            let verts = prop
                .mesh
                .verts
                .iter()
                .map(|v| BatchVert {
                    pos: v.pos,
                    normal: v.normal,
                    uv: v.uv,
                    tangent: v.tangent,
                })
                .collect();
            let mut batch = DestructibleBatch::new_with_profile(
                &mut world,
                0,
                policy.profile,
                0,
                0,
                prop.tint,
                0.0,
                verts,
                prop.mesh.indices.clone(),
            );
            batch.drawn_by_map = false;
            world.step();
            // Aim at an authored side face from outside along its own normal, so
            // the round lands on the surface the player sees.
            let (target, normal) = prop
                .mesh
                .verts
                .iter()
                .map(|v| (Vec3::from(v.pos), Vec3::from(v.normal)))
                .find(|(_, n)| n.y.abs() < 0.4 && n.x.abs() + n.z.abs() > 0.5)
                .expect("the prop has no side face to shoot");
            // Fire the AK-47 round the ballistics system sends: 12.5 structural
            // damage, 2.6 penetration, 0.065 m carve radius, every round into the
            // same 18 cm spot on that face.
            for shot in 0..12usize {
                let res = batch.apply_impact(&world, target, normal, -normal, 0.065, 12.5, 2.6);
                batch.rebuild_collider(&mut world);
                world.step();
                if res.breached || batch.has_hole {
                    return Some(shot + 1);
                }
            }
            None
        };

        let column = rounds_to_open("cq_metal_column").expect("the metal column never broke");
        let dome = rounds_to_open("cq_monument_dome").expect("the dome never broke");
        let spike = rounds_to_open("cq_monument_spike").expect("the spike never broke");
        // Anodized column and copper dome hold for more than a single round; the
        // slim spike snaps off sooner. Both orders follow the policy thresholds.
        assert!(
            column > 1,
            "the metal column opened on round {column}, thinner than its policy"
        );
        assert!(
            dome > 1,
            "the copper dome opened on round {dome}, thinner than its policy"
        );
        assert!(
            dome >= column,
            "dome ({dome}) should not be weaker than the column ({column})"
        );
        assert!(
            spike <= column,
            "spike ({spike}) should not outlast the column ({column})"
        );
    }

    /// A real rifle burst into every street prop the v0.2.8 pass added.
    ///
    /// The six new draws — the dark cast-iron lamp post, the bell shades, the
    /// granite plinths and the three paving tones — are built from the meshes
    /// the map actually draws and shot with the AK-47 round the ballistics
    /// system fires. Each one must resolve a live batch that owns a collider and
    /// keeps the hollow-shell limitation. The lamps open inside a short burst;
    /// the paving craters and throws granite but never opens a hole, because the
    /// engine treats a surface whose normal points up as floor and refuses to
    /// breach it (a shot-through plaza would drop the player into the void).
    #[test]
    fn a_rifle_burst_breaks_every_street_prop() {
        use crate::city_chunks::geography_cq::{
            PLAZA_DECK_Y, PLAZA_PAVEMENT_LIFT_M, PropMesh, paving_parts, street_parts,
        };
        use engine_physics::{BatchVert, DestructibleBatch, HybridPhysicsWorld};
        use glam::Vec3;

        /// Builds the live batch the map registers for a prop, with the physics
        /// world and the face a player would shoot.
        fn build(prop: &PropMesh) -> (HybridPhysicsWorld, DestructibleBatch, Vec3, Vec3) {
            let family = prop.texture.expect("street prop has no texture family");
            let policy = for_prop_texture(family)
                .unwrap_or_else(|| panic!("street prop texture {family} is not destructible"));
            assert!(
                policy.profile.thin_shell,
                "{family} dropped the hollow-shell limitation"
            );
            let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
            let verts = prop
                .mesh
                .verts
                .iter()
                .map(|v| BatchVert {
                    pos: v.pos,
                    normal: v.normal,
                    uv: v.uv,
                    tangent: v.tangent,
                })
                .collect();
            let mut batch = DestructibleBatch::new_with_profile(
                &mut world,
                0,
                policy.profile,
                0,
                0,
                prop.tint,
                0.0,
                verts,
                prop.mesh.indices.clone(),
            );
            batch.drawn_by_map = false;
            assert!(
                batch.collider.is_some(),
                "street prop {family} produced no destruction collider"
            );
            world.step();
            // Shoot the face the player sees: the normal most of the mesh
            // carries, so a paving slab is shot from above and a lamp post from
            // the side.
            let face = [
                Vec3::Y,
                Vec3::NEG_Y,
                Vec3::X,
                Vec3::NEG_X,
                Vec3::Z,
                Vec3::NEG_Z,
            ]
            .into_iter()
            .max_by_key(|c| {
                prop.mesh
                    .verts
                    .iter()
                    .filter(|v| Vec3::from(v.normal).dot(*c) > 0.85)
                    .count()
            })
            .expect("no face normal");
            let (target, normal) = prop
                .mesh
                .indices
                .chunks_exact(3)
                .filter_map(|tri| {
                    let a = Vec3::from(prop.mesh.verts[tri[0] as usize].pos);
                    let b = Vec3::from(prop.mesh.verts[tri[1] as usize].pos);
                    let c = Vec3::from(prop.mesh.verts[tri[2] as usize].pos);
                    let n = (b - a).cross(c - a).normalize_or_zero();
                    (n.dot(face) > 0.85).then_some(((a + b + c) / 3.0, n))
                })
                .next()
                .expect("the street prop has no face to shoot");
            (world, batch, target, normal)
        }

        let deck = PLAZA_DECK_Y + PLAZA_PAVEMENT_LIFT_M;

        // Iron post, bell shades and granite plinth: a burst opens each one.
        let mut fired: Vec<(&'static str, usize)> = Vec::new();
        for prop in street_parts(deck) {
            let (mut world, mut batch, target, normal) = build(&prop);
            let family = prop.texture.expect("texture family");
            let mut opened = None;
            for shot in 1..=6 {
                let res = batch.apply_impact(&world, target, normal, -normal, 0.065, 12.5, 2.6);
                batch.rebuild_collider(&mut world);
                world.step();
                if res.breached || batch.has_hole {
                    opened = Some(shot);
                    break;
                }
            }
            let opened = opened.unwrap_or_else(|| panic!("{family} survived six rifle rounds"));
            fired.push((family, opened));
        }
        assert_eq!(fired.len(), 3, "post, bell shades and plinth");

        // Paving slabs: the same burst carves the slab and throws granite, and
        // the floor rule keeps the square walkable so no hole ever opens.
        let mut slabs = 0usize;
        for prop in paving_parts(deck) {
            let (mut world, mut batch, target, normal) = build(&prop);
            let family = prop.texture.expect("texture family");
            let tris_before = batch.indices.len();
            let mut shards = 0usize;
            for _ in 0..3 {
                let res = batch.apply_impact(&world, target, normal, -normal, 0.065, 12.5, 2.6);
                shards += res.debris_shards.len();
                batch.rebuild_collider(&mut world);
                world.step();
            }
            assert!(
                batch.indices.len() > tris_before,
                "{family} paving slab was not carved by the burst"
            );
            assert!(shards > 0, "{family} paving slab threw no granite");
            assert!(!batch.has_hole, "{family} opened a hole in the plaza floor");
            slabs += 1;
        }
        assert_eq!(slabs, 3, "light, course and border paving tones");

        // Materials per surface: the post is metal, the shades glass, the
        // plinths and slabs stone.
        for (family, kind) in [
            ("cq_painted_metal", MaterialKind::Metal),
            ("cq_lamp_enamel", MaterialKind::Glass),
            ("cq_monument_granite", MaterialKind::Stone),
            ("cq_plaza_granite", MaterialKind::Stone),
        ] {
            assert_eq!(
                for_prop_texture(family).expect("policy").profile.props.kind,
                kind,
                "{family} has the wrong material baseline"
            );
        }
        // Glass pops on one round; iron and granite take a burst.
        for (family, shots) in &fired {
            assert!(
                *shots <= 4,
                "{family} needed {shots} rounds, more than a short burst"
            );
            if *family == "cq_lamp_enamel" {
                assert_eq!(*shots, 1, "the bell shade held for {shots} rounds");
            } else {
                assert!(*shots > 1, "{family} opened on the first round");
            }
        }
    }

    #[test]
    fn concrete_and_stone_need_sustained_fire() {
        for family in [
            "cq_board_concrete",
            "cq_panel_midrise",
            "cq_stone_tower_dark",
            "cq_stone_department",
            "cq_fin_tower",
        ] {
            let policy = for_facade_family(family);
            assert!(
                policy.profile.breach_threshold > 40.0,
                "{family} must survive a single round"
            );
            assert!(
                policy.profile.breach_threshold < 140.0,
                "{family} must open inside one magazine"
            );
        }
        let podium = for_podium();
        assert_eq!(podium.profile.props.kind, MaterialKind::Stone);
        assert_eq!(
            for_facade_family("cq_podium_frontage").label,
            podium.label,
            "slot 7 must resolve to the podium band, not the concrete fallback"
        );
    }

    #[test]
    fn every_shell_policy_declares_a_single_surface() {
        // Without `thin_shell` the thickness probe never finds a back face on a
        // facade quad and the wall silently becomes unbreachable.
        for family in FACADE_FAMILIES {
            assert!(for_facade_family(family).profile.thin_shell);
        }
        assert!(for_podium().profile.thin_shell);
        for family in [
            "cq_led_red",
            "cq_metal_column",
            "cq_monument_dome",
            "cq_monument_spike",
        ] {
            assert!(
                for_prop_texture(family)
                    .unwrap_or_else(|| panic!("{family} is not registered"))
                    .profile
                    .thin_shell,
                "{family} must keep the hollow-shell limitation"
            );
        }
    }

    #[test]
    fn concrete_and_stone_spall_at_rifle_scale() {
        // These families have no authored detail under the decal, so their
        // policy must demand a crater radius the mesh path actually deforms at.
        for family in [
            "cq_board_concrete",
            "cq_panel_midrise",
            "cq_stone_tower_dark",
            "cq_stone_department",
            "cq_fin_tower",
        ] {
            let policy = for_facade_family(family);
            assert!(
                policy.profile.min_effect_radius >= 0.11,
                "{family} would only leave a decal"
            );
        }
        assert!(for_podium().profile.min_effect_radius >= 0.11);
        // Glass and LED already pop through the Shatter style's radius gain.
        assert_eq!(
            for_facade_family("cq_glass_tower_blue")
                .profile
                .min_effect_radius,
            0.0
        );
    }

    #[test]
    fn every_landmark_model_is_registered_for_destruction() {
        use crate::city_chunks::geography_cq::landmark_props;
        use engine_physics::{BatchVert, DestructibleBatch, HybridPhysicsWorld};

        let props = landmark_props();
        assert!(!props.is_empty());
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let mut registered = 0;
        let mut families = std::collections::BTreeSet::new();
        for prop in props.iter().filter(|prop| !prop.mesh.indices.is_empty()) {
            let family = prop
                .texture
                .expect("CQ landmark model has no texture family");
            families.insert(family);
            let policy = for_prop_texture(family)
                .unwrap_or_else(|| panic!("landmark model texture {family} is not destructible"));
            let verts = prop
                .mesh
                .verts
                .iter()
                .map(|v| BatchVert {
                    pos: v.pos,
                    normal: v.normal,
                    uv: v.uv,
                    tangent: v.tangent,
                })
                .collect();
            let batch = DestructibleBatch::new_with_profile(
                &mut world,
                registered,
                policy.profile,
                0,
                registered as usize,
                prop.tint,
                0.0,
                verts,
                prop.mesh.indices.clone(),
            );
            assert!(
                batch.collider.is_some(),
                "landmark model {family} did not produce a destruction collider"
            );
            registered += 1;
        }
        // The v0.2.10 stone pass rebuilt these three monument parts; they must
        // keep registering as live batches, not fall back to static draws.
        for family in ["cq_monument_stone", "cq_plaza_granite", "cq_monument_band"] {
            assert!(
                families.contains(family),
                "{family} is no longer uploaded as a destructible landmark"
            );
        }
        assert!(props.iter().any(|prop| prop.mesh.indices.is_empty()));
        assert!(registered > 0);
    }

    /// v0.2.10 compatibility: every stone family the refreshed monument, plaza
    /// and wall draws use resolves to its own policy instead of the concrete
    /// fallback.
    #[test]
    fn v0210_refreshed_stone_textures_resolve_to_explicit_policies() {
        for (family, label) in [
            ("cq_monument_stone", "monument_stone"),
            ("cq_plaza_granite", "plaza_stone"),
            ("cq_monument_granite", "granite_stone"),
            ("cq_monument_band", "monument_band"),
            ("cq_plaza_terracotta", "plaza_terracotta"),
        ] {
            let policy = for_prop_texture(family)
                .unwrap_or_else(|| panic!("{family} has no demolition policy"));
            assert_ne!(
                policy.label, "concrete_default",
                "{family} silently fell back to the concrete default"
            );
            assert_eq!(policy.label, label, "{family} resolves to the wrong policy");
            assert_eq!(policy.profile.props.kind, MaterialKind::Stone);
            assert!(policy.profile.props.destructible);
            assert!(policy.profile.thin_shell, "{family} dropped thin_shell");
        }
        // The city wall and gate doors carry their own v0.2.9 policies.
        assert_eq!(for_city_wall().label, "city_wall_stone");
        assert_eq!(for_gate_door().label, "gate_timber_door");
        assert!(for_city_wall().profile.breach_threshold > 140.0);
        assert!(for_gate_door().profile.breach_threshold < 30.0);
    }

    #[test]
    fn destructible_monument_mesh_owns_its_bullet_collider() {
        use crate::city_chunks::geography_cq::{expansion_colliders, landmark_props};
        use engine_physics::{BatchVert, DestructibleBatch, HybridPhysicsWorld};
        use glam::Vec3;

        let prop = landmark_props()
            .into_iter()
            .find(|prop| prop.texture == Some("cq_monument_dome"))
            .expect("monument dome model");
        let policy = for_prop_texture("cq_monument_dome").expect("dome policy");
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        for proxy in expansion_colliders() {
            let tag = engine_physics::ColliderTag {
                kind: engine_physics::world::ColliderKind::StaticWorld,
                id: 0,
                material: MaterialKind::Concrete,
            };
            world.add_static_box(proxy.center, proxy.half, tag);
        }
        let verts: Vec<BatchVert> = prop
            .mesh
            .verts
            .iter()
            .map(|v| BatchVert {
                pos: v.pos,
                normal: v.normal,
                uv: v.uv,
                tangent: v.tangent,
            })
            .collect();
        let mut batch = DestructibleBatch::new_with_profile(
            &mut world,
            0,
            policy.profile,
            0,
            0,
            prop.tint,
            0.0,
            verts,
            prop.mesh.indices.clone(),
        );
        batch.drawn_by_map = false;
        assert!(
            batch.collider.is_some(),
            "the dome destructible batch has no physics collider"
        );

        world.step();
        let mut hit = None;
        for tri in prop.mesh.indices.chunks_exact(3) {
            let a = Vec3::from(prop.mesh.verts[tri[0] as usize].pos);
            let b = Vec3::from(prop.mesh.verts[tri[1] as usize].pos);
            let c = Vec3::from(prop.mesh.verts[tri[2] as usize].pos);
            let normal = (b - a).cross(c - a).normalize_or_zero();
            if normal.length_squared() < 0.9 {
                continue;
            }
            let target = (a + b + c) / 3.0;
            hit = engine_physics::cast_ray(&world, target + normal * 1.5, -normal, 3.0, true);
            if hit.is_some() {
                break;
            }
        }
        let hit = hit.expect("ray reaches the monument mesh");
        assert_eq!(
            hit.tag.kind,
            engine_physics::world::ColliderKind::DestructibleWorldBatch,
            "a static proxy intercepted a shot before the dome mesh"
        );
        assert_eq!(hit.tag.id, batch.id);
    }

    #[test]
    fn v0212_shop_hard_panel_never_falls_back_to_concrete_default() {
        let policy = for_shop_hard_panel();
        assert_ne!(policy.label, "concrete_default");
        assert_eq!(policy.label, "shop_hard_panel");
        assert_eq!(policy.profile.props.kind, MaterialKind::Metal);
        assert!(policy.profile.props.destructible);
        // A burst opens it; a single round does not.
        assert!(policy.profile.breach_threshold > 12.5);
    }
}
