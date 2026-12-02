
/// `CountOnEveryLayerPlacement.findOnGroundYPosition`.
fn on_ground_layer(ctx: &Ctx<'_, '_>, x: i32, start: i32, z: i32, wanted: i32) -> Option<i32> {
    let empty = |state: i32| ctx.is_air(state) || ctx.is_fluid(state);
    let mut layer = 0;
    let mut current = ctx.get(x, start, z);
    let mut y = start;
    while y > ctx.region.min_y() {
        let below = ctx.get(x, y - 1, z);
        if !empty(below) && empty(current) && !ctx.blocks.is(below, "minecraft:bedrock") {
            if layer == wanted {
                return Some(y);
            }
            layer += 1;
        }
        current = below;
        y -= 1;
    }
    None
}

/// `Feature.place`.
pub fn place_feature(ctx: &mut Ctx<'_, '_>, feature: &Feature, origin: Pos) -> bool {
    match feature {
        Feature::Ore {
            targets,
            size,
            discard_on_air,
            scattered,
        } => {
            if *scattered {
                super::features_place::place_scattered_ore(
                    ctx,
                    targets,
                    *size,
                    *discard_on_air,
                    origin,
                )
            } else {
                super::features_place::place_ore(ctx, targets, *size, *discard_on_air, origin)
            }
        }
        Feature::SimpleBlock(provider) => {
            super::features_place::place_simple_block(ctx, provider, origin)
        }
        Feature::BlockColumn {
            layers,
            direction,
            allowed,
            prioritize_tip,
        } => super::features_place::place_block_column(
            ctx,
            layers,
            *direction,
            allowed,
            *prioritize_tip,
            origin,
        ),
        Feature::RandomSelector { features, default } => {
            for (chance, feature) in features {
                if ctx.random.next_float() < *chance {
                    return place_placed(ctx, feature, origin, false);
                }
            }
            place_placed(ctx, default, origin, false)
        }
        Feature::SimpleRandomSelector(features) => {
            if features.is_empty() {
                return false;
            }
            let index = ctx.random.next_int_bounded(features.len() as i32) as usize;
            place_placed(ctx, &features[index], origin, false)
        }
        Feature::RandomBoolean(first, second) => {
            let chosen = if ctx.random.next_bool() {
                first
            } else {
                second
            };
            place_placed(ctx, chosen, origin, false)
        }
        Feature::WeightedRandomSelector(entries) => {
            match super::model::pick_weighted(entries, ctx.random).cloned() {
                Some(feature) => place_placed(ctx, &feature, origin, false),
                None => false,
            }
        }
        Feature::Sequence(features) => {
            let mut any = false;
            for feature in features {
                any |= place_placed(ctx, feature, origin, false);
            }
            any
        }
        Feature::Tree(config) => config.place(ctx, origin),
        Feature::Lake {
            fluid,
            barrier,
            can_place,
            replace_with_air_or_fluid,
            replace_with_barrier,
        } => super::features_place::place_lake(
            ctx,
            fluid,
            barrier,
            can_place,
            replace_with_air_or_fluid,
            replace_with_barrier,
            origin,
        ),
        Feature::Spring {
            state,
            requires_block_below,
            rock_count,
            hole_count,
            valid,
        } => super::features_place::place_spring(
            ctx,
            *state,
            *requires_block_below,
            *rock_count,
            *hole_count,
            valid,
            origin,
        ),
        Feature::Disk {
            provider,
            target,
            radius,
            half_height,
        } => super::features_place::place_disk(ctx, provider, target, radius, *half_height, origin),
        Feature::BlockBlob {
            state,
            can_place_on,
        } => super::features_place::place_block_blob(ctx, *state, can_place_on, origin),
        Feature::FreezeTopLayer => super::features_place::place_freeze_top_layer(ctx, origin),
        Feature::MonsterRoom => super::features_place::place_monster_room(ctx, origin),
        Feature::Geode(config) => super::features_place::place_geode(ctx, config, origin),
        Feature::Vines => super::features_extra::place_vines(ctx, origin),
        Feature::NoOp => false,
        Feature::NeighborSpread {
            block,
            accepted,
            can_replace,
            attempts,
            xz_offset,
            y_offset,
        } => super::features_extra::place_neighbor_spread(
            ctx,
            block,
            accepted,
            can_replace,
            attempts,
            xz_offset,
            y_offset,
            origin,
        ),
        Feature::Pillar {
            block,
            can_replace,
            chance,
            direction,
            cap,
        } => super::features_extra::place_pillar(
            ctx,
            block,
            can_replace,
            *chance,
            *direction,
            cap.as_ref(),
            origin,
        ),
        Feature::HugeMushroom {
            red,
            cap,
            stem,
            radius,
            can_place_on,
        } => super::features_extra::place_huge_mushroom(
            ctx,
            *red,
            cap,
            stem,
            *radius,
            can_place_on,
            origin,
        ),
        Feature::Multiface(config) => super::features_extra::place_multiface(ctx, config, origin),
        Feature::HugeFungus(config) => {
            super::features_extra::place_huge_fungus(ctx, config, origin)
        }
        Feature::EndSpikes => super::features_end::place_end_spikes(ctx, origin),
        Feature::EndIsland => super::features_end::place_end_island(ctx, origin),
        Feature::ChorusPlant => super::features_end::place_chorus_plant(ctx, origin),
        Feature::EndGateway { exit, exact } => {
            super::features_end::place_end_gateway(ctx, origin, exit.as_ref(), *exact)
        }
        Feature::FallenTree(config) => {
            super::features_extra::place_fallen_tree(ctx, config, origin)
        }
        Feature::Template(entries) => super::template::place_template(ctx, entries, origin),
        Feature::Unsupported(_) => false,
    }
}
