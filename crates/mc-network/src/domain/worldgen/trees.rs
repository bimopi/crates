//! Árboles: `TreeFeature` con sus colocadores de tronco y de copa y sus decoradores.
//!
//! Port de `TreeFeature`, `TrunkPlacer` (recto, bifurcado, gigante, jungla gigante,
//! roble oscuro, roble grande y curvado), `FoliagePlacer` (mancha, abeto, pino, pino
//! gigante, acacia, roble grande, roble oscuro, jungla gigante, arbusto, cerezo y
//! dispersa) y los decoradores de enredaderas, suelo, hojarasca y colmena. Los tipos que
//! faltan (cerezo, mangle, álamo) se aproximan con el tronco recto.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::blocks::BlockRegistry;
use super::model::{Ctx, IntProvider, StateProvider};
use super::random::BitRandom;

type Pos = (i32, i32, i32);

/// Las cuatro direcciones horizontales en el orden de `Direction.Plane.HORIZONTAL`.
const HORIZONTAL: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

#[derive(Debug, Clone)]
pub enum TrunkKind {
    Straight,
    Forking,
    Giant,
    MegaJungle,
    DarkOak,
    Fancy,
    Bending {
        min_height_for_leaves: i32,
        bend_length: IntProvider,
    },
}

#[derive(Debug, Clone)]
pub struct TrunkPlacer {
    kind: TrunkKind,
    base_height: i32,
    rand_a: i32,
    rand_b: i32,
}

#[derive(Debug, Clone)]
pub enum FoliageKind {
    Blob(i32),
    Spruce(IntProvider),
    Pine(IntProvider),
    MegaPine(IntProvider),
    Acacia,
    Fancy(i32),
    DarkOak,
    MegaJungle(i32),
    Bush(i32),
    RandomSpread(IntProvider, i32),
    /// `cherry_foliage_placer` simplificado como una mancha de 4 de alto.
    Cherry(IntProvider),
}

#[derive(Debug, Clone)]
pub struct FoliagePlacer {
    kind: FoliageKind,
    radius: IntProvider,
    offset: IntProvider,
}

#[derive(Debug, Clone)]
pub enum FeatureSize {
    Two {
        limit: i32,
        lower: i32,
        upper: i32,
        min_clipped: Option<i32>,
    },
    Three {
        limit: i32,
        upper_limit: i32,
        lower: i32,
        middle: i32,
        upper: i32,
        min_clipped: Option<i32>,
    },
}

#[derive(Debug, Clone)]
pub enum TreeDecorator {
    Beehive(f32),
    PlaceOnGround {
        tries: i32,
        radius: i32,
        height: i32,
        provider: StateProvider,
    },
    LeaveVine(f32),
    TrunkVine,
    AlterGround(StateProvider),
    Cocoa(f32),
    Other,
}

/// La configuración de un árbol (`TreeConfiguration` / `TreeFeature`).
#[derive(Debug, Clone)]
pub struct TreeConfig {
    trunk: StateProvider,
    foliage: StateProvider,
    below_trunk: Option<StateProvider>,
    trunk_placer: TrunkPlacer,
    foliage_placer: FoliagePlacer,
    minimum_size: FeatureSize,
    decorators: Vec<TreeDecorator>,
    ignore_vines: bool,
}

fn get_i32(value: &Value, key: &str, default: i32) -> i32 {
    value
        .get(key)
        .and_then(Value::as_i64)
        .map_or(default, |n| n as i32)
}

fn ints(value: &Value, key: &str, default: i32) -> IntProvider {
    value
        .get(key)
        .map_or(IntProvider::Constant(default), IntProvider::parse)
}

impl TreeConfig {
    pub fn parse(
        value: &Value,
        blocks: &BlockRegistry,
        provider: &dyn Fn(&Value) -> Option<StateProvider>,
    ) -> Option<Self> {
        let trunk = provider(value.get("trunk_provider")?)?;
        let foliage = provider(value.get("foliage_provider")?)?;
        let below_trunk = value.get("below_trunk_provider").and_then(provider);
        let trunk_value = value.get("trunk_placer")?;
        let trunk_type = trunk_value
            .get("type")?
            .as_str()?
            .trim_start_matches("minecraft:");
        let kind = match trunk_type {
            "forking_trunk_placer" => TrunkKind::Forking,
            "giant_trunk_placer" => TrunkKind::Giant,
            "mega_jungle_trunk_placer" => TrunkKind::MegaJungle,
            "dark_oak_trunk_placer" => TrunkKind::DarkOak,
            "fancy_trunk_placer" => TrunkKind::Fancy,
            "bending_trunk_placer" => TrunkKind::Bending {
                min_height_for_leaves: get_i32(trunk_value, "min_height_for_leaves", 1),
                bend_length: ints(trunk_value, "bend_length", 1),
            },
            _ => TrunkKind::Straight,
        };
        let trunk_placer = TrunkPlacer {
            kind,
            base_height: get_i32(trunk_value, "base_height", 4),
            rand_a: get_i32(trunk_value, "height_rand_a", 0),
            rand_b: get_i32(trunk_value, "height_rand_b", 0),
        };
        let foliage_value = value.get("foliage_placer")?;
        let foliage_type = foliage_value
            .get("type")?
            .as_str()?
            .trim_start_matches("minecraft:");
        let height = get_i32(foliage_value, "height", 3);
        let foliage_kind = match foliage_type {
            "spruce_foliage_placer" => FoliageKind::Spruce(ints(foliage_value, "trunk_height", 0)),
            "pine_foliage_placer" => FoliageKind::Pine(ints(foliage_value, "height", 3)),
            "mega_pine_foliage_placer" => {
                FoliageKind::MegaPine(ints(foliage_value, "crown_height", 13))
            }
            "acacia_foliage_placer" => FoliageKind::Acacia,
            "fancy_foliage_placer" => FoliageKind::Fancy(height),
            "dark_oak_foliage_placer" => FoliageKind::DarkOak,
            "jungle_foliage_placer" => FoliageKind::MegaJungle(height),
            "bush_foliage_placer" => FoliageKind::Bush(height),
            "random_spread_foliage_placer" => FoliageKind::RandomSpread(
                ints(foliage_value, "foliage_height", 2),
                get_i32(foliage_value, "leaf_placement_attempts", 128),
            ),
            "cherry_foliage_placer" => FoliageKind::Cherry(ints(foliage_value, "height", 5)),
            _ => FoliageKind::Blob(height),
        };
        let foliage_placer = FoliagePlacer {
            kind: foliage_kind,
            radius: ints(foliage_value, "radius", 2),
            offset: ints(foliage_value, "offset", 0),
        };
        let size_value = value.get("minimum_size").unwrap_or(&Value::Null);
        let min_clipped = size_value
            .get("min_clipped_height")
            .and_then(Value::as_i64)
            .map(|n| n as i32);
        let minimum_size = match size_value.get("type").and_then(Value::as_str) {
            Some("minecraft:three_layers_feature_size") => FeatureSize::Three {
                limit: get_i32(size_value, "limit", 1),
                upper_limit: get_i32(size_value, "upper_limit", 1),
                lower: get_i32(size_value, "lower_size", 0),
                middle: get_i32(size_value, "middle_size", 1),
                upper: get_i32(size_value, "upper_size", 1),
                min_clipped,
            },
            _ => FeatureSize::Two {
                limit: get_i32(size_value, "limit", 1),
                lower: get_i32(size_value, "lower_size", 0),
                upper: get_i32(size_value, "upper_size", 1),
                min_clipped,
            },
        };
        let decorators = value
            .get("decorators")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|decorator| {
                let probability = decorator
                    .get("probability")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as f32;
                match decorator
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim_start_matches("minecraft:")
                {
                    "beehive" => TreeDecorator::Beehive(probability),
                    "leave_vine" => TreeDecorator::LeaveVine(probability),
                    "trunk_vine" => TreeDecorator::TrunkVine,
                    "cocoa" => TreeDecorator::Cocoa(probability),
                    "alter_ground" => decorator
                        .get("provider")
                        .and_then(provider)
                        .map_or(TreeDecorator::Other, TreeDecorator::AlterGround),
                    "place_on_ground" => decorator
                        .get("block_state_provider")
                        .and_then(provider)
                        .map_or(TreeDecorator::Other, |provider| {
                            TreeDecorator::PlaceOnGround {
                                tries: get_i32(decorator, "tries", 128),
                                radius: get_i32(decorator, "radius", 2),
                                height: get_i32(decorator, "height", 1),
                                provider,
                            }
                        }),
                    _ => TreeDecorator::Other,
                }
            })
            .collect();
        let _ = blocks;
        Some(Self {
            trunk,
            foliage,
            below_trunk,
            trunk_placer,
            foliage_placer,
            minimum_size,
            decorators,
            ignore_vines: value
                .get("ignore_vines")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

/// Lo que va poniendo el árbol: troncos, hojas y decoración.
#[derive(Default)]
struct Placed {
    trunks: HashSet<Pos>,
    foliage: HashSet<Pos>,
    decorations: HashSet<Pos>,
}

#[derive(Debug, Clone, Copy)]
struct Attachment {
    pos: Pos,
    radius_offset: i32,
    height_offset: i32,
    double_trunk: bool,
}

impl Attachment {
    fn new(pos: Pos, radius_offset: i32, double_trunk: bool) -> Self {
        Self {
            pos,
            radius_offset,
            height_offset: 0,
            double_trunk,
        }
    }
}

/// `TreeFeature.validTreePos`: aire o algo que un árbol puede pisar.
fn valid_tree_pos(ctx: &Ctx<'_, '_>, pos: Pos) -> bool {
    let state = ctx.get(pos.0, pos.1, pos.2);
    ctx.is_air(state) || ctx.blocks.in_tag(state, "minecraft:replaceable_by_trees")
}

fn is_free(ctx: &Ctx<'_, '_>, pos: Pos) -> bool {
    valid_tree_pos(ctx, pos)
        || ctx
            .blocks
            .in_tag(ctx.get(pos.0, pos.1, pos.2), "minecraft:logs")
}

fn is_air_or_leaves(ctx: &Ctx<'_, '_>, pos: Pos) -> bool {
    let state = ctx.get(pos.0, pos.1, pos.2);
    ctx.is_air(state) || ctx.blocks.in_tag(state, "minecraft:leaves")
}
impl TreeConfig {

    // ---- decoradores ------------------------------------------------------

    fn decorate(
        &self,
        ctx: &mut Ctx<'_, '_>,
        decorator: &TreeDecorator,
        logs: &[Pos],
        leaves: &[Pos],
        placed: &mut Placed,
    ) {
        let vine = |ctx: &Ctx<'_, '_>, side: &str| {
            ctx.blocks
                .default_state("minecraft:vine")
                .and_then(|state| ctx.blocks.with_property(state, side, "true"))
        };
        let air = |ctx: &Ctx<'_, '_>, pos: Pos| ctx.is_air(ctx.get(pos.0, pos.1, pos.2));
        let set = |ctx: &mut Ctx<'_, '_>, pos: Pos, state: i32, placed: &mut Placed| {
            ctx.set(pos.0, pos.1, pos.2, state);
            placed.decorations.insert(pos);
        };
        // Lado de la enredadera que mira al bloque del que cuelga: oeste → `east`...
        let sides = [
            ((-1, 0), "east"),
            ((1, 0), "west"),
            ((0, -1), "south"),
            ((0, 1), "north"),
        ];
        match decorator {
            TreeDecorator::Beehive(probability) => {
                // La colmena necesita una entidad de bloque con abejas: solo se gasta la
                // tirada para no desplazar el resto de la aleatoriedad del árbol.
                let _ = ctx.random.next_float() < *probability;
            }
            TreeDecorator::TrunkVine => {
                for log in logs {
                    for ((dx, dz), side) in sides {
                        if ctx.random.next_int_bounded(3) > 0 {
                            let pos = (log.0 + dx, log.1, log.2 + dz);
                            if air(ctx, pos) {
                                if let Some(state) = vine(ctx, side) {
                                    set(ctx, pos, state, placed);
                                }
                            }
                        }
                    }
                }
            }
            TreeDecorator::LeaveVine(probability) => {
                for leaf in leaves {
                    for ((dx, dz), side) in sides {
                        if ctx.random.next_float() < *probability {
                            let mut pos = (leaf.0 + dx, leaf.1, leaf.2 + dz);
                            if air(ctx, pos) {
                                if let Some(state) = vine(ctx, side) {
                                    set(ctx, pos, state, placed);
                                    let mut left = 4;
                                    pos.1 -= 1;
                                    while air(ctx, pos) && left > 0 {
                                        set(ctx, pos, state, placed);
                                        pos.1 -= 1;
                                        left -= 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            TreeDecorator::Cocoa(probability) => {
                if ctx.random.next_float() >= *probability || logs.is_empty() {
                    return;
                }
                let base_y = logs[0].1;
                for log in logs.iter().filter(|log| log.1 - base_y <= 2) {
                    for ((dx, dz), facing) in [
                        ((0, -1), "south"),
                        ((1, 0), "west"),
                        ((0, 1), "north"),
                        ((-1, 0), "east"),
                    ] {
                        if ctx.random.next_float() <= 0.25 {
                            let pos = (log.0 + dx, log.1, log.2 + dz);
                            if air(ctx, pos) {
                                let age = ctx.random.next_int_bounded(3).to_string();
                                if let Some(state) = ctx
                                    .blocks
                                    .default_state("minecraft:cocoa")
                                    .and_then(|state| ctx.blocks.with_property(state, "age", &age))
                                    .and_then(|state| {
                                        ctx.blocks.with_property(state, "facing", facing)
                                    })
                                {
                                    set(ctx, pos, state, placed);
                                }
                            }
                        }
                    }
                }
            }
            TreeDecorator::AlterGround(provider) => {
                let Some(min_y) = logs.first().map(|log| log.1) else {
                    return;
                };
                let bases: Vec<Pos> = logs.iter().filter(|log| log.1 == min_y).copied().collect();
                for pos in bases {
                    for corner in [(-1, -1), (2, -1), (-1, 2), (2, 2)] {
                        alter_circle(
                            ctx,
                            provider,
                            (pos.0 + corner.0, pos.1, pos.2 + corner.1),
                            placed,
                        );
                    }
                    for _ in 0..5 {
                        let placement = ctx.random.next_int_bounded(64);
                        let (xx, zz) = (placement % 8, placement / 8);
                        if xx == 0 || xx == 7 || zz == 0 || zz == 7 {
                            alter_circle(
                                ctx,
                                provider,
                                (pos.0 - 3 + xx, pos.1, pos.2 - 3 + zz),
                                placed,
                            );
                        }
                    }
                }
            }
            TreeDecorator::PlaceOnGround {
                tries,
                radius,
                height,
                provider,
            } => {
                let Some(first) = logs.first() else {
                    return;
                };
                let min_y = first.1;
                let (mut min_x, mut max_x, mut min_z, mut max_z) =
                    (first.0, first.0, first.2, first.2);
                for log in logs.iter().filter(|log| log.1 == min_y) {
                    min_x = min_x.min(log.0);
                    max_x = max_x.max(log.0);
                    min_z = min_z.min(log.2);
                    max_z = max_z.max(log.2);
                }
                for _ in 0..*tries {
                    let x = ctx.random.between_inclusive(min_x - radius, max_x + radius);
                    let y = ctx.random.between_inclusive(min_y - height, min_y + height);
                    let z = ctx.random.between_inclusive(min_z - radius, max_z + radius);
                    let above = ctx.get(x, y + 1, z);
                    let ground = ctx.get(x, y, z);
                    let open = ctx.is_air(above) || ctx.blocks.is(above, "minecraft:vine");
                    let no_leaves = ctx.region.height_at(
                        super::region::HeightmapKind::MotionBlockingNoLeaves,
                        x,
                        z,
                    );
                    if open
                        && ctx.is_solid(ground)
                        && !ctx.blocks.in_tag(ground, "minecraft:leaves")
                        && no_leaves <= y + 1
                    {
                        if let Some(state) = provider.state(ctx, x, y + 1, z) {
                            set(ctx, (x, y + 1, z), state, placed);
                        }
                    }
                }
            }
            TreeDecorator::Other => {}
        }
    }
}
include!("trees/place_to_dark_oak_trunk.rs");
include!("trees/fancy_trunk_to_tree_shape.rs");
