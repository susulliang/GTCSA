use super::*;

fn sequence_rows() -> Vec<&'static LotRow> {
    let rows: Vec<&'static LotRow> = geography_cq::lots()
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .collect();
    SIX_BUILDING_SEQUENCE
        .iter()
        .map(|id| {
            *rows
                .iter()
                .find(|row| row.osm_id == Some(*id))
                .unwrap_or_else(|| panic!("sequence id {id} must exist in the lot document"))
        })
        .collect()
}

fn table() -> VariantMaterialTable {
    VariantMaterialTable {
        ids: (0..VARIANT_ASSETS.len()).collect(),
    }
}

/// Layers each recipe draws; the emission match must agree.
fn recipe_uses_layer(recipe: FrontageRecipe, layer: AccentLayer) -> bool {
    recipe.uses_layer(layer)
}

#[test]
fn inventory_matches_registered_families() {
    let inventory = gold_route_inventory();
    assert_eq!(inventory.len(), geography_cq::FACADE_FAMILIES.len());
    for (slot, entry) in inventory.iter().enumerate() {
        assert_eq!(entry.family, geography_cq::FACADE_FAMILIES[slot]);
        assert_eq!(entry.uv_repeat_m, geography_cq::FACADE_TILE_UV_M[slot]);
        let (_, rough, metallic) = entry.fallback;
        assert!((0.0..=1.0).contains(&rough), "{} roughness", entry.family);
        assert!((0.0..=1.0).contains(&metallic), "{} metallic", entry.family);
        // No inventory tint may push a family further than 5 %.
        for axis in [entry.tint.x, entry.tint.y, entry.tint.z] {
            assert!(
                (0.95..=1.05).contains(&axis),
                "{} tint {axis} outside the ±5 % contract",
                entry.family
            );
        }
    }
    // The cream family stays in the inventory and stays unpinned.
    let cream = inventory
        .iter()
        .find(|entry| entry.family == CREAM_FAMILY)
        .expect("cream family present");
    assert!(cream.landmark.is_none());
    // The three 解放碑 framing families are pinned and keep tint one.
    for family in [
        "cq_glass_tower_teal",
        "cq_glass_tower_bronze",
        "cq_podium_facets",
    ] {
        let entry = inventory
            .iter()
            .find(|entry| entry.family == family)
            .expect("framing family present");
        assert!(entry.landmark.is_some(), "{family} must be pinned");
        assert_eq!(entry.tint, Vec3::ONE);
    }
}

#[test]
fn every_variant_material_is_exclusive_named_and_has_a_disposition() {
    for asset in VARIANT_ASSETS.iter() {
        assert!(
            asset.id.starts_with("cq_fv_"),
            "{} must use the exclusive cq_fv_ prefix",
            asset.id
        );
        assert!(
            !geography_cq::FACADE_FAMILIES.contains(&asset.id),
            "{} must not shadow a shipped family",
            asset.id
        );
        assert!(
            asset.id != CREAM_FAMILY,
            "the cream family can never be replaced by a variant"
        );
        match asset.demolition {
            VariantDemolition::Facade(family) => {
                assert!(
                    geography_cq::FACADE_FAMILIES.contains(&family),
                    "{} delegates to unknown family {family}",
                    asset.id
                );
                // The delegation must land on a real policy, not the
                // concrete default that swallows unknown families.
                let policy = cbd_demolition::for_facade_family(family);
                assert_ne!(
                    policy.label, "concrete_default",
                    "{} falls through to the default policy via {family}",
                    asset.id
                );
            }
            VariantDemolition::Dressing => {
                assert!(
                    demolition_for(asset).is_none(),
                    "{} is dressing but resolves a policy",
                    asset.id
                );
            }
        }
    }
    // No duplicate ids: one asset, one material slot.
    let mut ids: Vec<&str> = VARIANT_ASSETS.iter().map(|asset| asset.id).collect();
    ids.sort_unstable();
    let unique = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), unique, "variant ids must be unique");
}

#[test]
fn every_new_family_resolves_a_real_demolition_policy() {
    // The explicit v0.2.13 guard: a new surface may delegate to an existing
    // family, but it may never fall through to the catch-all concrete
    // default.  `concrete_default` is a gameplay decision, not a bucket.
    for asset in VARIANT_ASSETS.iter() {
        if let VariantDemolition::Facade(family) = asset.demolition {
            let policy = cbd_demolition::for_facade_family(family);
            assert_ne!(
                policy.label, "concrete_default",
                "{} delegates to {family}, which resolves concrete_default",
                asset.id
            );
        }
    }
    // A landmark face may only name materials that exist and that register.
    for face in LANDMARK_FACES.iter() {
        assert!(
            asset_slot(face.skin).is_some(),
            "{} names missing skin {}",
            face.label,
            face.skin
        );
        for (asset_id, _) in face.layers {
            let slot = asset_slot(asset_id)
                .unwrap_or_else(|| panic!("{} names missing layer {asset_id}", face.label));
            let asset = &VARIANT_ASSETS[slot];
            if let VariantDemolition::Facade(family) = asset.demolition {
                assert_ne!(
                    cbd_demolition::for_facade_family(family).label,
                    "concrete_default",
                    "{} layer {asset_id} falls to concrete_default",
                    face.label
                );
            }
        }
    }
}

#[test]
fn landmark_faces_cover_named_towers_and_stay_inside_the_budget() {
    let rows: Vec<&'static LotRow> = geography_cq::lots()
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .collect();
    let mut checked = 0usize;
    for face in LANDMARK_FACES.iter() {
        let row = *rows
            .iter()
            .find(|row| row.osm_id == Some(face.osm_id))
            .unwrap_or_else(|| panic!("landmark {} has no parcel", face.label));
        assert!(
            geography_cq::skyline_tower(row.osm_id).is_some(),
            "{} must be a verified skyline tower",
            face.label
        );
        assert!(matches!(
            choose_recipe(&lot_facts(row)),
            RecipeChoice::Pinned(_)
        ));
        let base = geography_cq::lot_base_y(row);
        let height = geography_cq::lot_height(row).max(3.0);
        let mut mesh = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let skin = asset_slot(face.skin).expect("skin in library");
        push_landmark_layer(&mut mesh, row, face, base, height, AccentLayer::Skin, skin);
        for (asset_id, layer) in face.layers {
            let slot = asset_slot(asset_id).expect("layer in library");
            push_landmark_layer(&mut mesh, row, face, base, height, *layer, slot);
        }
        assert!(
            !mesh.verts.is_empty(),
            "{} emitted no landmark geometry",
            face.label
        );
        // Same silhouette contract as the procedural accents.
        let (sin, cos) = row.yaw_rad.sin_cos();
        let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
        for vertex in &mesh.verts {
            let dx = vertex.pos[0] - row.center[0];
            let dz = vertex.pos[2] - row.center[1];
            let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
            let outside = (local.x.abs() - half.x).max(local.y.abs() - half.y);
            assert!(
                outside <= MAX_ACCENT_PROUD_M + 0.01,
                "{} accent {outside:.3} m outside its footprint",
                face.label
            );
        }
        // A landmark face is an overlay, not a new tower: keep each one
        // well under the six-building accent budget so the v0.2.12 render
        // budget is not regressed.
        assert!(
            mesh.verts.len() < 6_000,
            "{} landmark face is {} vertices",
            face.label,
            mesh.verts.len()
        );
        checked += 1;
    }
    assert_eq!(checked, LANDMARK_FACES.len());
    assert!(checked >= 6, "the named landmark set must stay complete");
}

#[test]
fn composed_core_shows_a_materially_wider_library() {
    // The owner complaint was that the CBD read as a handful of repeated
    // facades.  Count what a walk through the composed core actually sees:
    // at least eight of the ten recipes and a broad spread of compositions.
    let mut recipes: Vec<&str> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    for chunk in &geography_cq::lots().chunks {
        for row in &chunk.lots {
            if !variant_eligible(row) {
                continue;
            }
            let facts = lot_facts(row);
            let RecipeChoice::Variant(recipe) = choose_recipe(&facts) else {
                continue;
            };
            recipes.push(recipe.id());
            keys.push(composition_key(row));
        }
    }
    recipes.sort_unstable();
    recipes.dedup();
    keys.sort_unstable();
    keys.dedup();
    println!(
        "DIVERSITY recipes = {} / {}  compositions = {}",
        recipes.len(),
        FrontageRecipe::ALL.len(),
        keys.len()
    );
    assert!(
        recipes.len() >= 8,
        "the composed core must show at least eight recipes, got {recipes:?}"
    );
    assert!(
        keys.len() >= 30,
        "the composed core must show at least 30 distinct compositions, got {}",
        keys.len()
    );
}

#[test]
fn every_recipe_has_a_complete_layer_set() {
    for recipe in FrontageRecipe::ALL {
        for layer in AccentLayer::ALL {
            if !recipe_uses_layer(recipe, layer) {
                continue;
            }
            assert!(
                accent_slot(recipe, layer, 0).is_some(),
                "{} has no {} material",
                recipe.id(),
                layer.id()
            );
        }
        // Every finish must resolve every drawn layer, so a building can
        // never fall back to an untextured slot.
        for finish in 0..3u8 {
            for layer in AccentLayer::ALL {
                if recipe_uses_layer(recipe, layer) {
                    assert!(
                        accent_slot(recipe, layer, finish).is_some(),
                        "{} finish {finish} misses {}",
                        recipe.id(),
                        layer.id()
                    );
                }
            }
        }
        // Two skin finishes per recipe is what makes neighbours separate.
        assert!(
            layer_assets(recipe, AccentLayer::Skin).len() >= 3,
            "{} needs three skin finishes so a same-recipe cluster can separate",
            recipe.id()
        );
    }
}

#[test]
fn recipe_is_stable_across_calls_and_reloads() {
    for row in sequence_rows() {
        let first = choose_recipe(&lot_facts(row));
        for _ in 0..8 {
            assert_eq!(first, choose_recipe(&lot_facts(row)));
        }
        let plan = plan_for(row).expect("sequence parcel is inside the composed core");
        let again = plan_for(row).expect("plan is stable");
        assert_eq!(plan.finish, again.finish);
        assert_eq!(plan.rhythm, again.rhythm);
        assert_eq!(plan.bays, again.bays);
        assert_eq!(composition_key(row), composition_key(row));
    }
    // The whole schedule is a pure function of the committed document.
    let first = finish_schedule().clone();
    assert_eq!(&first, finish_schedule());
}

#[test]
fn recipes_respond_to_district_use_and_band() {
    let base = LotFacts {
        district: District::Jiefangbei,
        use_: LotUse::Office,
        band: HeightBand::Tower,
        height_m: 120.0,
        hash: 0,
        pin: None,
    };
    assert_eq!(
        choose_recipe(&base),
        RecipeChoice::Variant(FrontageRecipe::Office)
    );
    // District moves the same use/band to the hillside palette.
    let hillside = LotFacts {
        district: District::Hongyadong,
        ..base
    };
    assert_eq!(
        choose_recipe(&hillside),
        RecipeChoice::Variant(FrontageRecipe::CivicHillside)
    );
    // Use moves retail at podium height to the retail recipe.
    let retail = LotFacts {
        use_: LotUse::Retail,
        band: HeightBand::Podium,
        height_m: 18.0,
        ..base
    };
    assert_eq!(
        choose_recipe(&retail),
        RecipeChoice::Variant(FrontageRecipe::RetailHighRise)
    );
    // Band moves mixed-use from retail to older mixed-use to office.
    let mut mixed = LotFacts {
        use_: LotUse::MixedUse,
        band: HeightBand::Podium,
        height_m: 18.0,
        ..base
    };
    assert_eq!(
        choose_recipe(&mixed),
        RecipeChoice::Variant(FrontageRecipe::RetailHighRise)
    );
    mixed.band = HeightBand::MidRise;
    mixed.height_m = 60.0;
    assert_eq!(
        choose_recipe(&mixed),
        RecipeChoice::Variant(FrontageRecipe::OlderMixedUse)
    );
    mixed.band = HeightBand::Tower;
    mixed.height_m = 140.0;
    assert_eq!(
        choose_recipe(&mixed),
        RecipeChoice::Variant(FrontageRecipe::Office)
    );
    // A civic parcel is civic at any band.
    let civic = LotFacts {
        use_: LotUse::Civic,
        ..base
    };
    assert_eq!(
        choose_recipe(&civic),
        RecipeChoice::Variant(FrontageRecipe::CivicHillside)
    );
    // A pinned parcel never reaches the table at all.
    let pinned = LotFacts {
        pin: Some("test"),
        ..base
    };
    assert_eq!(choose_recipe(&pinned), RecipeChoice::Pinned("test"));
}

#[test]
fn pinned_landmarks_and_sightline_never_take_a_variant() {
    let mut pinned = 0;
    for chunk in &geography_cq::lots().chunks {
        for row in &chunk.lots {
            let facts = lot_facts(row);
            if geography_cq::skyline_tower(row.osm_id).is_some() {
                pinned += 1;
                assert!(matches!(choose_recipe(&facts), RecipeChoice::Pinned(_)));
                if let Some(plan) = plan_for(row) {
                    assert!(plan.recipe.is_none(), "{} took a variant", row.name);
                    assert_eq!(
                        composition_key(row),
                        format!("pinned:{}", facts.pin.unwrap())
                    );
                }
            }
        }
    }
    assert!(pinned >= 10, "the verified skyline table must stay pinned");
    // The sightline is a real corridor: a point on the axis is inside, a
    // point behind the monument is not.
    assert!(MONUMENT_SIGHTLINE.contains(
        MONUMENT_SIGHTLINE.origin + MONUMENT_SIGHTLINE.direction * 100.0,
        4.0
    ));
    assert!(!MONUMENT_SIGHTLINE.contains(
        MONUMENT_SIGHTLINE.origin - MONUMENT_SIGHTLINE.direction * 100.0,
        4.0
    ));
}

impl FacadePlan {
    fn batches_are_empty(&self) -> bool {
        self.recipe.is_none()
    }
}

#[test]
fn six_building_sequence_meets_the_composition_gate() {
    let rows = sequence_rows();
    assert_eq!(
        rows.len(),
        6,
        "the capture sequence must resolve six parcels"
    );
    let entries = six_building_sequence();
    assert_eq!(entries.len(), 6);
    // Neighbouring entries never repeat a composition...
    for pair in entries.windows(2) {
        assert_ne!(
            pair[0].key, pair[1].key,
            "neighbouring blocks share a composition: {}",
            pair[0].label
        );
    }
    // ...and the sequence as a whole shows at least four distinct ones.
    let mut keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
    keys.sort_unstable();
    keys.dedup();
    assert!(
        keys.len() >= 4,
        "six buildings must show at least four compositions, got {keys:?}"
    );
    // Three different recipes across the sequence prove the palette is not
    // one look.
    let mut recipes: Vec<&str> = entries
        .iter()
        .filter_map(|entry| entry.recipe.map(|recipe| recipe.id()))
        .collect();
    recipes.sort_unstable();
    recipes.dedup();
    assert!(
        recipes.len() >= 3,
        "the sequence must mix at least three variant recipes, got {recipes:?}"
    );
    // Adjacent buildings separate in greyscale, not only in hue.
    for pair in entries.windows(2) {
        let gap = (pair[0].luminance - pair[1].luminance).abs();
        assert!(
            gap >= 0.02,
            "{} -> {} only differs by {gap:.4} luminance",
            pair[0].label,
            pair[1].label
        );
    }
    // And the sequence is reproducible, not a lucky hash draw.
    let again = six_building_sequence();
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.key.clone())
            .collect::<Vec<_>>(),
        again
            .iter()
            .map(|entry| entry.key.clone())
            .collect::<Vec<_>>()
    );
}

#[test]
fn adjacent_buildings_separate_in_greyscale() {
    // Each composed parcel must read apart from its nearest composed
    // neighbour in black and white; the finish schedule is what guarantees
    // it.  Coincident lots (the document carries a podium and a tower record
    // for the same OSM footprint) are one building and are skipped.
    let mut rows: Vec<&LotRow> = geography_cq::lots()
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .collect();
    rows.sort_by_key(|row| (row.center[0].to_bits(), row.center[1].to_bits(), row.id));
    let mut checked = 0usize;
    let mut worst = f32::MAX;
    for (index, a) in rows.iter().enumerate() {
        let Some(plan_a) = plan_for(a) else { continue };
        if plan_a.recipe.is_none() {
            continue;
        }
        let centre_a = Vec2::from(a.center);
        let nearest = rows
            .iter()
            .enumerate()
            .filter(|(other_index, _other)| *other_index != index)
            .filter_map(|(_, other)| {
                let distance = Vec2::from(other.center).distance(centre_a);
                if distance > NEIGHBOUR_SEPARATION_M || distance < 2.0 {
                    return None;
                }
                plan_for(other)
                    .filter(|plan| plan.recipe.is_some())
                    .map(|plan| (distance, plan, *other))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0));
        let Some((distance, plan_b, other)) = nearest else {
            continue;
        };
        checked += 1;
        let luminance = greyscale_gap(&plan_a, &plan_b);
        worst = worst.min(luminance);
        assert!(
            luminance >= 0.02,
            "{} and {} are {:.1} m apart, luminance gap {luminance:.4} ({:?} vs {:?})",
            a.name,
            other.name,
            distance,
            composition_key(a),
            composition_key(other)
        );
    }
    assert!(checked > 20, "the composed core must have neighbours");
    assert!(worst >= 0.02);
}

#[test]
fn bay_variation_is_restrained_and_hueless() {
    for chunk in &geography_cq::lots().chunks {
        for row in &chunk.lots {
            let Some(plan) = plan_for(row) else {
                continue;
            };
            let facts = lot_facts(row);
            let bays = bay_variation(&facts);
            for tone in 0..2 {
                let tint = bay_tint(&bays, tone);
                // Pure value: no channel may move relative to another.
                assert!((tint.x - tint.y).abs() < 1e-6 && (tint.y - tint.z).abs() < 1e-6);
                assert!((1.0 - BAY_VALUE_STEP - 1e-6..=1.0 + 1e-6).contains(&tint.x));
            }
            let block = plan.palette.tint_bias;
            for axis in [block.x, block.y, block.z] {
                assert!(
                    (0.97..=1.03).contains(&axis),
                    "block tint {axis} must stay inside ±3 %"
                );
            }
            assert!(bays.depth_jitter_m <= 0.03);
        }
    }
}

#[test]
fn accents_stay_inside_the_silhouette_budget() {
    let mut total = 0usize;
    for row in sequence_rows() {
        let Some(plan) = plan_for(row) else {
            continue;
        };
        let mut mesh = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let base = geography_cq::lot_base_y(row);
        let height = geography_cq::lot_height(row);
        for layer in AccentLayer::ALL {
            push_layer(&mut mesh, row, &plan, base, height, layer, 0);
        }
        total += mesh.verts.len();
        // Nothing may stand further than the proud budget outside the
        // parcel's own rectangle (corners included).
        let (sin, cos) = row.yaw_rad.sin_cos();
        let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
        for vertex in &mesh.verts {
            let dx = vertex.pos[0] - row.center[0];
            let dz = vertex.pos[2] - row.center[1];
            let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
            let outside = (local.x.abs() - half.x).max(local.y.abs() - half.y);
            assert!(
                outside <= MAX_ACCENT_PROUD_M + 0.01,
                "accent {outside:.3} m outside the footprint of {}",
                row.name
            );
        }
    }
    assert!(total > 0, "the sequence must emit geometry");
    assert!(total < 12_000, "accent budget blown: {total} vertices");
}

#[test]
fn build_variants_is_pure_and_idempotent() {
    let plans = geography_cq::chunk_plans();
    let before = plans
        .iter()
        .map(|plan| {
            (
                plan.cx,
                plan.cz,
                plan.mesh.high_tris(),
                plan.mesh.hlod_tris(),
            )
        })
        .collect::<Vec<_>>();
    let (first, report_a) = build_variants(&plans, &table());
    let after = plans
        .iter()
        .map(|plan| {
            (
                plan.cx,
                plan.cz,
                plan.mesh.high_tris(),
                plan.mesh.hlod_tris(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        before, after,
        "build_variants must not touch the chunk plans"
    );
    let (second, report_b) = build_variants(&plans, &table());
    assert_eq!(report_a, report_b, "two builds must report the same census");
    assert!(
        report_a.buildings > 0,
        "the composed core must produce variants"
    );
    assert_eq!(report_a.batches, report_b.batches);
    let digest = |chunks: &[VariantChunk]| {
        let mut bytes = Vec::new();
        for chunk in chunks {
            for batch in &chunk.batches {
                for vertex in &batch.mesh.verts {
                    for value in vertex.pos.iter().chain(vertex.normal.iter()) {
                        bytes.extend_from_slice(&value.to_bits().to_le_bytes());
                    }
                }
            }
        }
        bytes
    };
    assert_eq!(digest(&first), digest(&second));
    // Every batch names a real material slot and a policy or dressing.
    for chunk in &first {
        for batch in &chunk.batches {
            assert!(batch.material_id < VARIANT_ASSETS.len());
            assert!(!batch.mesh.verts.is_empty());
            let asset = &VARIANT_ASSETS[batch.asset];
            assert_eq!(
                batch.policy.is_some(),
                !matches!(asset.demolition, VariantDemolition::Dressing)
            );
        }
    }
}

#[test]
fn capture_gate_report() {
    // Prints the numbers the capture report quotes, and fails if any of the
    // gate conditions regress.
    let entries = six_building_sequence();
    println!("GATE six-building sequence (north axis, west to east):");
    for entry in &entries {
        println!(
            "GATE  {:>12} {:>18} {:>6.1} m  {:<8} lum {:.3}  {}",
            entry.osm_id,
            entry.label,
            entry.height_m,
            entry.recipe.map_or("pinned", |recipe| recipe.id()),
            entry.luminance,
            entry.key
        );
    }
    let mut keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
    keys.sort_unstable();
    keys.dedup();
    let mut recipes: Vec<&str> = entries
        .iter()
        .filter_map(|entry| entry.recipe.map(|recipe| recipe.id()))
        .collect();
    recipes.sort_unstable();
    recipes.dedup();
    println!(
        "GATE distinct compositions = {} / recipes = {}",
        keys.len(),
        recipes.len()
    );
    for pair in entries.windows(2) {
        println!(
            "GATE adjacent gap {:.3}  {} -> {}",
            (pair[0].luminance - pair[1].luminance).abs(),
            pair[0].label,
            pair[1].label
        );
    }
    assert!(keys.len() >= 4);
    assert!(recipes.len() >= 3);
    for pair in entries.windows(2) {
        assert!((pair[0].luminance - pair[1].luminance).abs() >= 0.02);
    }

    let plans = geography_cq::chunk_plans();
    let baseline_high: usize = plans.iter().map(|plan| plan.mesh.high_tris()).sum();
    let baseline_hlod: usize = plans.iter().map(|plan| plan.mesh.hlod_tris()).sum();
    let (chunks, report) = build_variants(&plans, &table());
    println!("CENSUS {}", report.summary());
    println!(
        "CENSUS baseline high_tris = {baseline_high}, hlod_tris = {baseline_hlod}; variant tris = {} ({:.1} % of high)",
        report.tris,
        100.0 * report.tris as f32 / baseline_high.max(1) as f32
    );
    println!(
        "CENSUS hlod untouched = {}",
        plans
            .iter()
            .map(|plan| plan.mesh.hlod_tris())
            .sum::<usize>()
            == baseline_hlod
    );
    let empty = chunks
        .iter()
        .filter(|chunk| chunk.batches.is_empty())
        .count();
    println!("CENSUS chunks without variants = {empty}");
    assert!(report.buildings > 20, "the composed core must be populated");
    assert_eq!(
        plans
            .iter()
            .map(|plan| plan.mesh.hlod_tris())
            .sum::<usize>(),
        baseline_hlod,
        "the far HLOD must stay untouched"
    );
    // Batches are bounded: at most two tones per material per chunk.
    for chunk in &chunks {
        assert!(chunk.batches.len() <= VARIANT_ASSETS.len() * 2);
    }
}

#[test]
fn tier_tables_match_the_massing_contract() {
    // Pinned copy of `geography_cq::TIER_SCALES` / `TIER_SHARES` (private).
    // If the massing changes these, this test and the skin both need the new
    // numbers, otherwise a skin would close a setback.
    assert_eq!(TIER_SCALES[0], [1.0, 0.78, 0.58]);
    assert_eq!(TIER_SCALES[1], [1.0, 0.78, 0.58]);
    assert_eq!(TIER_SCALES[2], [1.0, 0.68, 0.52]);
    assert_eq!(TIER_SHARES[0], [1.0, 0.0, 0.0]);
    assert_eq!(TIER_SHARES[1], [0.68, 0.32, 0.0]);
    assert_eq!(TIER_SHARES[2], [0.55, 0.30, 0.15]);
    // Every tier stack ends exactly at the roof.
    for chunk in &geography_cq::lots().chunks {
        for row in &chunk.lots {
            let base = geography_cq::lot_base_y(row);
            let height = geography_cq::lot_height(row);
            let bounds = tier_bounds(row, base, height);
            assert!(!bounds.is_empty());
            assert!((bounds[0].0 - base).abs() < 1e-3);
            assert!((bounds[bounds.len() - 1].1 - (base + height)).abs() < 1e-3);
            for pair in bounds.windows(2) {
                assert!(
                    (pair[0].1 - pair[1].0).abs() < 1e-3,
                    "tier stacks must join"
                );
            }
        }
    }
}

#[test]
fn skin_follows_tier_setbacks() {
    let mut checked = 0usize;
    for chunk in &geography_cq::lots().chunks {
        for row in &chunk.lots {
            if geography_cq::lot_tiers(row) < 2 {
                continue;
            }
            let Some(plan) = plan_for(row) else {
                continue;
            };
            if plan.recipe.is_none() {
                continue;
            }
            let base = geography_cq::lot_base_y(row);
            let height = geography_cq::lot_height(row);
            let first_top = first_tier_top(row, base, height);
            let mut mesh = CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            };
            push_layer(&mut mesh, row, &plan, base, height, AccentLayer::Skin, 0);
            push_layer(&mut mesh, row, &plan, base, height, AccentLayer::Skin, 1);
            let (sin, cos) = row.yaw_rad.sin_cos();
            let mut lower = 0.0f32;
            let mut upper = 0.0f32;
            for vertex in &mesh.verts {
                let dx = vertex.pos[0] - row.center[0];
                let dz = vertex.pos[2] - row.center[1];
                let extent = (dx * cos + dz * sin)
                    .abs()
                    .max((-dx * sin + dz * cos).abs());
                if vertex.pos[1] <= first_top + 0.01 {
                    lower = lower.max(extent);
                } else {
                    upper = upper.max(extent);
                }
            }
            assert!(lower > 0.0, "tiered skin must emit the street tier");
            if upper > 0.0 {
                checked += 1;
                assert!(
                    upper < lower - 0.5,
                    "{} skin closes its setback: {upper:.2} vs {lower:.2}",
                    row.name
                );
            }
        }
    }
    assert!(
        checked > 0,
        "the slice must contain a tiered composed tower"
    );
}

#[test]
fn variant_manifest_matches_the_library() {
    let manifest: serde_json::Value =
        serde_json::from_str(VARIANT_MANIFEST).expect("variant manifest is valid JSON");
    let families = manifest["families"]
        .as_array()
        .expect("manifest carries families");
    assert_eq!(families.len(), VARIANT_ASSETS.len());
    for asset in VARIANT_ASSETS.iter() {
        let record = families
            .iter()
            .find(|record| record["id"] == asset.id)
            .unwrap_or_else(|| panic!("{} missing from the manifest", asset.id));
        assert_eq!(record["license"], "CC0-1.0");
        assert_eq!(record["layer"], asset.layer.id());
        // Every family records the real building/style it is grounded in.
        assert!(
            record["source_building"]
                .as_str()
                .is_some_and(|value| !value.is_empty()),
            "{} has no source_building",
            asset.id
        );
        assert!(
            record["style"]
                .as_str()
                .is_some_and(|value| !value.is_empty()),
            "{} has no style",
            asset.id
        );
        let files = record["files"].as_object().expect("file digests");
        for name in ["albedo.jpg", "normal.jpg", "rough.jpg"] {
            let digest = files[name]["sha256"].as_str().expect("sha256");
            assert_eq!(digest.len(), 64, "{} {name} digest", asset.id);
        }
        let tile_u = record["metres_per_tile"].as_f64().expect("tile u") as f32;
        let tile_v = record["metres_per_tile_v"].as_f64().expect("tile v") as f32;
        assert!(
            (tile_u - asset.tile_m.0).abs() < 1e-4,
            "{} tile u",
            asset.id
        );
        assert!(
            (tile_v - asset.tile_m.1).abs() < 1e-4,
            "{} tile v",
            asset.id
        );
        let rgb = record["fallback"]["rgb"].as_array().expect("fallback rgb");
        let declared = Vec3::new(
            rgb[0].as_f64().unwrap() as f32,
            rgb[1].as_f64().unwrap() as f32,
            rgb[2].as_f64().unwrap() as f32,
        );
        assert!(
            (declared - asset.fallback.0).length() < 1e-3,
            "{} fallback drifted from the bake",
            asset.id
        );
    }
    // Every landmark face's skin and layers are manifest families.
    for face in LANDMARK_FACES.iter() {
        for id in std::iter::once(face.skin).chain(face.layers.iter().map(|(id, _)| *id)) {
            assert!(
                families.iter().any(|record| record["id"] == id),
                "{} references {id}, which has no bake record",
                face.label
            );
        }
    }
}

#[test]
fn variant_assets_are_shipped_on_disk() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(VARIANT_TEXTURE_ROOT);
    for asset in VARIANT_ASSETS.iter() {
        let dir = root.join(asset.id);
        assert!(dir.is_dir(), "missing variant pack {}", dir.display());
        for name in ["albedo.jpg", "normal.jpg", "rough.jpg", "roughness.jpg"] {
            assert!(dir.join(name).is_file(), "{} missing {name}", asset.id);
        }
    }
}

#[test]
fn corridor_zones_and_ac_condensers_stay_in_bounds() {
    assert_eq!(corridor_zone(388.1, 647.6), Some(CorridorZone::MinzuCbd));
    assert_eq!(
        corridor_zone(523.3, 317.4),
        Some(CorridorZone::LinjiangPlaza)
    );
    assert_eq!(
        corridor_zone(449.0, 255.5),
        Some(CorridorZone::DaijiaxiangWest)
    );
    assert_eq!(
        corridor_zone(544.8, 198.0),
        Some(CorridorZone::CangbaiHongyadong)
    );
    assert_eq!(corridor_zone(120.0, 60.0), None);

    let mut emitted = 0usize;
    for chunk in &geography_cq::lots().chunks {
        for row in &chunk.lots {
            if !matches!(
                corridor_zone(row.center[0], row.center[1]),
                Some(
                    CorridorZone::LinjiangPlaza
                        | CorridorZone::DaijiaxiangWest
                        | CorridorZone::CangbaiHongyadong
                )
            ) {
                continue;
            }
            let Some(plan) = plan_for(row) else { continue };
            if plan.recipe.is_none() {
                continue;
            }
            let base = geography_cq::lot_base_y(row);
            let height = geography_cq::lot_height(row).max(3.0);
            let mut mesh = CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            };
            let facts = lot_facts(row);
            if push_ac_condensers(&mut mesh, row, base, height, &plan.rhythm, facts.hash) {
                emitted += 1;
                let (sin, cos) = row.yaw_rad.sin_cos();
                let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
                for vertex in &mesh.verts {
                    let dx = vertex.pos[0] - row.center[0];
                    let dz = vertex.pos[2] - row.center[1];
                    let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                    let outside = (local.x.abs() - half.x).max(local.y.abs() - half.y);
                    assert!(
                        outside <= MAX_ACCENT_PROUD_M + 0.01,
                        "AC condenser {outside:.3} m outside footprint of {}",
                        row.name
                    );
                }
            }
        }
    }
    assert!(
        emitted > 0,
        "expected AC condenser accents in corridor Zones 2-4"
    );
}

#[test]
fn corridor_signage_and_ac_units_attach_flush_to_walls() {
    let mut signed_by_zone = [0usize; 4];
    let mut checked_brackets = 0usize;
    let mut checked_ac = 0usize;
    let mut checked_skirts = 0usize;

    for chunk in &geography_cq::lots().chunks {
        for row in &chunk.lots {
            let Some(zone) = corridor_zone(row.center[0], row.center[1]) else {
                continue;
            };
            let Some(plan) = plan_for(row) else { continue };
            let Some(_recipe) = plan.recipe else { continue };
            let base = geography_cq::lot_base_y(row);
            let foot = geography_cq::lot_foot_bottom(row).min(base - 0.04);
            let height = geography_cq::lot_height(row).max(3.0);
            let facts = lot_facts(row);
            let (sin, cos) = row.yaw_rad.sin_cos();
            let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
            let skin_half = half + Vec2::splat(SKIN_PROUD_M);

            // (a) Verify signage brackets embed flush into the wall plane
            // (at least one vertex inside skin_half + 0.02 m).
            let mut sign_mesh = CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            };
            let mut bracket_mesh = CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            };
            if push_corridor_signage(
                &mut sign_mesh,
                &mut bracket_mesh,
                row,
                base,
                height,
                &plan.rhythm,
                facts.hash,
            ) {
                let zi = match zone {
                    CorridorZone::MinzuCbd => 0,
                    CorridorZone::LinjiangPlaza => 1,
                    CorridorZone::DaijiaxiangWest => 2,
                    CorridorZone::CangbaiHongyadong => 3,
                };
                signed_by_zone[zi] += 1;
                assert!(
                    !bracket_mesh.verts.is_empty(),
                    "corridor signage on {} must emit steel mounting brackets",
                    row.name
                );
                let mut min_proud = f32::MAX;
                let mut max_outside = f32::NEG_INFINITY;
                for vertex in bracket_mesh.verts.iter().chain(sign_mesh.verts.iter()) {
                    let dx = vertex.pos[0] - row.center[0];
                    let dz = vertex.pos[2] - row.center[1];
                    let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                    let outside = (local.x.abs() - half.x).max(local.y.abs() - half.y);
                    max_outside = max_outside.max(outside);
                }
                for vertex in &bracket_mesh.verts {
                    let dx = vertex.pos[0] - row.center[0];
                    let dz = vertex.pos[2] - row.center[1];
                    let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                    let proud_of_skin =
                        (local.x.abs() - skin_half.x).max(local.y.abs() - skin_half.y);
                    min_proud = min_proud.min(proud_of_skin);
                }
                assert!(
                    min_proud <= 0.02,
                    "sign bracket on {} floats {min_proud:.3} m from skin wall",
                    row.name
                );
                let mut min_proud_sign = f32::MAX;
                for vertex in &sign_mesh.verts {
                    let dx = vertex.pos[0] - row.center[0];
                    let dz = vertex.pos[2] - row.center[1];
                    let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                    let proud_of_skin =
                        (local.x.abs() - skin_half.x).max(local.y.abs() - skin_half.y);
                    min_proud_sign = min_proud_sign.min(proud_of_skin);
                }
                assert!(
                    min_proud_sign <= 0.02,
                    "sign body on {} floats {min_proud_sign:.3} m from skin wall",
                    row.name
                );
                assert!(
                    max_outside <= MAX_ACCENT_PROUD_M + 0.01,
                    "signage on {} exceeds MAX_ACCENT_PROUD_M ({max_outside:.3})",
                    row.name
                );
                checked_brackets += 1;
            }

            // (b) Verify AC condenser rear rails embed into the wall plane.
            let mut ac_mesh = CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            };
            if push_ac_condensers(&mut ac_mesh, row, base, height, &plan.rhythm, facts.hash) {
                let mut min_proud = f32::MAX;
                for vertex in &ac_mesh.verts {
                    let dx = vertex.pos[0] - row.center[0];
                    let dz = vertex.pos[2] - row.center[1];
                    let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                    let proud_of_skin =
                        (local.x.abs() - skin_half.x).max(local.y.abs() - skin_half.y);
                    min_proud = min_proud.min(proud_of_skin);
                }
                assert!(
                    min_proud <= 0.02,
                    "AC unit on {} floats {min_proud:.3} m from skin wall",
                    row.name
                );
                checked_ac += 1;
            }

            // (c) Verify skin & plinth skirt reach down to lot_foot_bottom.
            let mut skin_mesh = CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            };
            if push_skin(
                &mut skin_mesh,
                row,
                base,
                height,
                plan.rhythm.bay_m,
                (3.0, 3.0),
                0,
                false,
            ) || push_skin(
                &mut skin_mesh,
                row,
                base,
                height,
                plan.rhythm.bay_m,
                (3.0, 3.0),
                1,
                false,
            ) {
                let min_y = skin_mesh
                    .verts
                    .iter()
                    .map(|v| v.pos[1])
                    .fold(f32::INFINITY, f32::min);
                assert!(
                    min_y <= foot + 0.02,
                    "skin skirt on {} stops at {min_y:.3}, above foot_bottom {foot:.3}",
                    row.name
                );
                checked_skirts += 1;
            }
        }
    }
    assert!(
        signed_by_zone.iter().all(|&c| c > 0),
        "every corridor zone must receive signage, got {signed_by_zone:?}"
    );
    assert!(
        checked_brackets > 10,
        "expected >=10 corridor buildings with brackets"
    );
    assert!(checked_ac > 0, "expected AC units on corridor buildings");
    assert!(
        checked_skirts > 10,
        "expected grounded skin skirts on corridor buildings"
    );
}

fn check_finite(mesh: &CpuMesh, label: &str) {
    for vertex in &mesh.verts {
        for value in vertex.pos.iter().chain(vertex.normal.iter()) {
            assert!(value.is_finite(), "{label}: non-finite vertex {vertex:?}");
        }
    }
}

/// Furthest a vertex stands outside the tier footprint that contains its y.
fn max_outside(mesh: &CpuMesh, row: &LotRow, base: f32, height: f32) -> f32 {
    let (sin, cos) = row.yaw_rad.sin_cos();
    let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
    mesh.verts
        .iter()
        .map(|vertex| {
            let dx = vertex.pos[0] - row.center[0];
            let dz = vertex.pos[2] - row.center[1];
            let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
            let scale = tier_scale_at(row, base, height, vertex.pos[1]);
            let scaled = half * scale;
            (local.x.abs() - scaled.x).max(local.y.abs() - scaled.y)
        })
        .fold(f32::NEG_INFINITY, f32::max)
}

#[test]
fn facade_depth_kit_emits_ledges_reveals_and_roof_clutter() {
    let mut ledge_tall = (0.0f32, 0usize);
    let mut ledge_short = (f32::MAX, 0usize);
    let mut reveal_tall = (0.0f32, 0usize);
    let mut reveal_short = (f32::MAX, 0usize);
    let mut checked_ledges = 0usize;
    let mut checked_reveals = 0usize;
    let mut checked_services = 0usize;
    for chunk in &geography_cq::lots().chunks {
        for row in &chunk.lots {
            let Some(plan) = plan_for(row) else { continue };
            let Some(recipe) = plan.recipe else { continue };
            let base = geography_cq::lot_base_y(row);
            let height = geography_cq::lot_height(row).max(3.0);
            let facts = lot_facts(row);

            let mut ledges = CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            };
            if push_storey_ledges(&mut ledges, row, base, height, &plan.rhythm, (3.0, 3.6)) {
                check_finite(&ledges, "storey ledges");
                let outside = max_outside(&ledges, row, base, height);
                assert!(
                    outside <= MAX_ACCENT_PROUD_M + 0.01,
                    "ledge {outside:.3} m outside footprint of {}",
                    row.name
                );
                assert!(
                    outside > SKIN_PROUD_M + 0.05,
                    "storey ledges must project past the skin on {}: {outside:.3}",
                    row.name
                );
                let min_y = ledges
                    .verts
                    .iter()
                    .map(|v| v.pos[1])
                    .fold(f32::INFINITY, f32::min);
                let max_y = ledges
                    .verts
                    .iter()
                    .map(|v| v.pos[1])
                    .fold(f32::NEG_INFINITY, f32::max);
                assert!(min_y > base + 2.0, "ledges must stay above the shop band");
                let roof_band = plan.rhythm.cap_m.max(plan.rhythm.parapet_m).max(0.6);
                if height >= 24.0 {
                    assert!(
                        max_y >= base + height - roof_band - 0.5,
                        "roof cornice missing on {}",
                        row.name
                    );
                }
                if height > ledge_tall.0 {
                    ledge_tall = (height, ledges.verts.len());
                }
                if height < ledge_short.0 {
                    ledge_short = (height, ledges.verts.len());
                }
                checked_ledges += 1;
            }

            if recipe.form().reveal {
                let mut reveals = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                if push_window_reveals(&mut reveals, row, base, height, &plan.rhythm, (3.0, 3.6)) {
                    check_finite(&reveals, "window reveals");
                    let outside = max_outside(&reveals, row, base, height);
                    assert!(
                        outside <= MAX_ACCENT_PROUD_M + 0.01,
                        "window reveal {outside:.3} m outside {}",
                        row.name
                    );
                    assert!(
                        outside > SKIN_PROUD_M + WINDOW_REVEAL_DEPTH_M - 0.01,
                        "window reveal must project its frame depth on {}: {outside:.3}",
                        row.name
                    );
                    if height > reveal_tall.0 {
                        reveal_tall = (height, reveals.verts.len());
                    }
                    if height < reveal_short.0 {
                        reveal_short = (height, reveals.verts.len());
                    }
                    checked_reveals += 1;
                }
            }

            if checked_services < 12 {
                let mut services = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                if push_roof_and_wall_services(
                    &mut services,
                    row,
                    base,
                    height,
                    &plan.rhythm,
                    (3.0, 3.6),
                ) {
                    check_finite(&services, "roof and wall services");
                    let outside = max_outside(&services, row, base, height);
                    assert!(
                        outside <= MAX_ACCENT_PROUD_M + 0.01,
                        "roof services {outside:.3} m outside {}",
                        row.name
                    );
                    let max_y = services
                        .verts
                        .iter()
                        .map(|v| v.pos[1])
                        .fold(f32::NEG_INFINITY, f32::max);
                    let top = base + height;
                    assert!(
                        max_y > top + 0.2,
                        "parapet coping must rise above the roof of {}",
                        row.name
                    );
                    if height >= 24.0 {
                        assert!(
                            max_y > top + 1.8,
                            "rooftop tank/antenna missing on {}: {max_y} vs {top}",
                            row.name
                        );
                    }
                    checked_services += 1;
                }
            }
            let _ = facts;
        }
    }
    assert!(checked_ledges >= 10, "expected storey ledges on variants");
    assert!(
        checked_reveals >= 2,
        "expected window reveals on reveal recipes"
    );
    assert!(
        checked_services >= 10,
        "expected rooftop clutter on variants"
    );
    assert!(
        ledge_tall.1 > ledge_short.1,
        "ledge count must scale with storeys: tall {} h={} vs short {} h={}",
        ledge_tall.1,
        ledge_tall.0,
        ledge_short.1,
        ledge_short.0
    );
    assert!(
        reveal_tall.1 > reveal_short.1,
        "reveal count must scale with storeys: tall {} h={} vs short {} h={}",
        reveal_tall.1,
        reveal_tall.0,
        reveal_short.1,
        reveal_short.0
    );
}

#[test]
fn shopfront_depth_and_sign_boxes_are_extruded() {
    let mut checked_entrance = 0usize;
    let mut checked_awning = 0usize;
    let mut checked_signs = 0usize;
    for chunk in &geography_cq::lots().chunks {
        for row in &chunk.lots {
            let Some(plan) = plan_for(row) else { continue };
            let Some(recipe) = plan.recipe else { continue };
            let base = geography_cq::lot_base_y(row);
            let height = geography_cq::lot_height(row).max(3.0);
            let form = recipe.form();
            let facts = lot_facts(row);
            if form.entrance && checked_entrance < 8 {
                let mut mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                assert!(push_entrance(
                    &mut mesh,
                    row,
                    base,
                    height,
                    &plan.rhythm,
                    (3.0, 3.6)
                ));
                check_finite(&mesh, "entrance");
                let outside = max_outside(&mesh, row, base, height);
                assert!(
                    outside <= MAX_ACCENT_PROUD_M + 0.01,
                    "entrance {outside:.3} m outside {}",
                    row.name
                );
                assert!(
                    outside > SKIN_PROUD_M + 0.6,
                    "entrance portal must project its canopy hood on {}: {outside:.3}",
                    row.name
                );
                checked_entrance += 1;
            }
            if form.awning && checked_awning < 8 {
                let mut mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                assert!(push_awning(
                    &mut mesh,
                    row,
                    base,
                    height,
                    &plan.rhythm,
                    (3.0, 3.6),
                    0
                ));
                check_finite(&mesh, "awning");
                let outside = max_outside(&mesh, row, base, height);
                assert!(
                    outside <= MAX_ACCENT_PROUD_M + 0.01,
                    "awning {outside:.3} m outside {}",
                    row.name
                );
                assert!(
                    outside > SKIN_PROUD_M + 0.9,
                    "awning canopy must project its full depth on {}: {outside:.3}",
                    row.name
                );
                // The bay must carry more than the bare canopy slab.
                assert!(mesh.verts.len() > 20, "awning shopfront depth missing");
                checked_awning += 1;
            }
            if corridor_zone(row.center[0], row.center[1]).is_none()
                && height >= 7.0
                && checked_signs < 10
            {
                let mut sign_mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                let mut frame_mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                if push_facade_sign_boxes(
                    &mut sign_mesh,
                    &mut frame_mesh,
                    row,
                    base,
                    height,
                    &plan.rhythm,
                    facts.hash,
                ) {
                    check_finite(&sign_mesh, "sign face");
                    check_finite(&frame_mesh, "sign frame");
                    assert!(
                        !sign_mesh.verts.is_empty(),
                        "sign box on {} has no emissive face",
                        row.name
                    );
                    let (sin, cos) = row.yaw_rad.sin_cos();
                    let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
                    let frame_min = frame_mesh
                        .verts
                        .iter()
                        .map(|v| {
                            let dx = v.pos[0] - row.center[0];
                            let dz = v.pos[2] - row.center[1];
                            let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                            let scaled = half * tier_scale_at(row, base, height, v.pos[1]);
                            (local.x.abs() - scaled.x).max(local.y.abs() - scaled.y)
                        })
                        .fold(f32::INFINITY, f32::min);
                    let frame_max = max_outside(&frame_mesh, row, base, height);
                    let sign_max = max_outside(&sign_mesh, row, base, height);
                    assert!(
                        frame_max <= MAX_ACCENT_PROUD_M + 0.01,
                        "sign frame {frame_max:.3} m outside {}",
                        row.name
                    );
                    assert!(
                        frame_max > SKIN_PROUD_M + 0.25,
                        "sign cabinet must be extruded on {}: {frame_max:.3}",
                        row.name
                    );
                    assert!(
                        sign_max < frame_max - 0.01,
                        "emissive face must sit recessed inside the frame on {}: {sign_max:.3} vs {frame_max:.3}",
                        row.name
                    );
                    assert!(
                        frame_min <= SKIN_PROUD_M + 0.02,
                        "sign frame must anchor flush into the wall on {}: {frame_min:.3}",
                        row.name
                    );
                    checked_signs += 1;
                }
            }
        }
    }
    assert!(checked_entrance >= 3, "expected portal entrances");
    assert!(checked_awning >= 3, "expected shop awnings");
    assert!(checked_signs >= 3, "expected 3D sign boxes on core parcels");
}

#[test]
fn podium_and_crown_belts_break_the_skin_material() {
    let mut checked_podium = 0usize;
    let mut checked_crown = 0usize;
    for chunk in &geography_cq::lots().chunks {
        for row in &chunk.lots {
            let Some(plan) = plan_for(row) else { continue };
            let Some(recipe) = plan.recipe else { continue };
            let base = geography_cq::lot_base_y(row);
            let height = geography_cq::lot_height(row).max(3.0);
            let form = recipe.form();
            if !form.plinth && checked_podium < 6 {
                let mut mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                if push_podium_belt(&mut mesh, row, base, height, &plan.rhythm, (2.0, 1.0)) {
                    check_finite(&mesh, "podium belt");
                    let outside = max_outside(&mesh, row, base, height);
                    assert!(
                        outside <= MAX_ACCENT_PROUD_M + 0.01,
                        "podium belt {outside:.3} m outside {}",
                        row.name
                    );
                    assert!(
                        outside > SKIN_PROUD_M + 0.05,
                        "podium belt must project past the skin on {}",
                        row.name
                    );
                    let max_y = mesh
                        .verts
                        .iter()
                        .map(|v| v.pos[1])
                        .fold(f32::NEG_INFINITY, f32::max);
                    assert!(max_y > base + 1.5, "podium belt too short on {}", row.name);
                    checked_podium += 1;
                }
            }
            if !form.cap && !form.parapet && checked_crown < 6 {
                let mut mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                if push_crown_belt(&mut mesh, row, base, height, &plan.rhythm, (2.4, 2.4)) {
                    check_finite(&mesh, "crown belt");
                    let outside = max_outside(&mesh, row, base, height);
                    assert!(
                        outside <= MAX_ACCENT_PROUD_M + 0.01,
                        "crown belt {outside:.3} m outside {}",
                        row.name
                    );
                    assert!(
                        outside > SKIN_PROUD_M + 0.05,
                        "crown belt must project past the skin on {}",
                        row.name
                    );
                    let max_y = mesh
                        .verts
                        .iter()
                        .map(|v| v.pos[1])
                        .fold(f32::NEG_INFINITY, f32::max);
                    assert!(
                        max_y > base + height - 1.0,
                        "crown belt must sit under the roof on {}",
                        row.name
                    );
                    checked_crown += 1;
                }
            }
        }
    }
    assert!(
        checked_podium >= 3,
        "expected podium belts on plinthless recipes"
    );
    assert!(
        checked_crown >= 1,
        "expected crown belts on capless recipes"
    );

    // The built variant chunks must carry the new depth materials.
    let plans = geography_cq::chunk_plans();
    let (chunks, report) = build_variants(&plans, &table());
    let sign_slot = asset_slot("cq_fv_sign_frame_red").expect("sign asset");
    let frame_slot = asset_slot("cq_fv_mullion_fin_silver").expect("frame asset");
    assert!(
        report.per_asset[sign_slot] > 0 && report.per_asset[frame_slot] > 0,
        "3D sign boxes and frames must reach the built chunks"
    );
    let mut has_core_sign = false;
    for chunk in &chunks {
        for batch in &chunk.batches {
            if batch.asset == sign_slot && chunk.cx != i16::MIN {
                has_core_sign = true;
            }
        }
    }
    assert!(has_core_sign);
}
