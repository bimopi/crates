//! Las características (`Feature` de vanilla 26.3, la carpeta `worldgen/feature`) y la
//! colocación de una característica colocada (`FeaturePlacer`).
//!
//! Portadas: menas (`ore`, `scattered_ore`), bloque simple, columna de bloques (caña,
//! algas, cactus...), los selectores (`random_selector`, `simple_random_selector`,
//! `random_boolean_selector`, `weighted_random_selector`), `sequence`/`overlay`, árboles,
//! lagos, manantiales, discos (arena, arcilla, grava), rocas del bosque (`block_blob`),
//! hielo y nieve de la capa superior, mazmorras (`monster_room`), geodas, las islas
//! pequeñas del End, el coral (chorus) y la puerta de regreso. El resto se carga como
//! `Unsupported` y no coloca nada (el informe del cargador las cuenta).

use std::sync::Arc;

use super::model::{
    BlockPredicate, BlockSet, Ctx, IntProvider, PlacedFeature, Placement, RuleTest, StateProvider,
};
use super::random::BitRandom;
use super::region::HeightmapKind;
use super::trees::TreeConfig;

type Pos = (i32, i32, i32);

/// Una característica configurada.
#[derive(Debug)]
pub enum Feature {
    Ore {
        targets: Vec<(RuleTest, i32)>,
        size: i32,
        discard_on_air: f32,
        scattered: bool,
    },
    SimpleBlock(StateProvider),
    BlockColumn {
        layers: Vec<(IntProvider, StateProvider)>,
        direction: Pos,
        allowed: BlockPredicate,
        prioritize_tip: bool,
    },
    RandomSelector {
        features: Vec<(f32, Arc<PlacedFeature>)>,
        default: Arc<PlacedFeature>,
    },
    SimpleRandomSelector(Vec<Arc<PlacedFeature>>),
    RandomBoolean(Arc<PlacedFeature>, Arc<PlacedFeature>),
    WeightedRandomSelector(Vec<(Arc<PlacedFeature>, i32)>),
    /// `sequence` y `overlay`: todas, una detrás de otra.
    Sequence(Vec<Arc<PlacedFeature>>),
    Tree(Box<TreeConfig>),
    Lake {
        fluid: StateProvider,
        barrier: StateProvider,
        can_place: BlockPredicate,
        replace_with_air_or_fluid: BlockPredicate,
        replace_with_barrier: BlockPredicate,
    },
    Spring {
        state: i32,
        requires_block_below: bool,
        rock_count: i32,
        hole_count: i32,
        valid: BlockSet,
    },
    Disk {
        provider: StateProvider,
        target: BlockPredicate,
        radius: IntProvider,
        half_height: i32,
    },
    BlockBlob {
        state: i32,
        can_place_on: BlockPredicate,
    },
    FreezeTopLayer,
    MonsterRoom,
    Geode(Box<GeodeConfig>),
    Vines,
    NoOp,
    NeighborSpread {
        block: StateProvider,
        accepted: BlockSet,
        can_replace: BlockPredicate,
        attempts: IntProvider,
        xz_offset: IntProvider,
        y_offset: IntProvider,
    },
    Pillar {
        block: StateProvider,
        can_replace: BlockPredicate,
        chance: f32,
        direction: Pos,
        cap: Option<Arc<PlacedFeature>>,
    },
    HugeMushroom {
        red: bool,
        cap: StateProvider,
        stem: StateProvider,
        radius: i32,
        can_place_on: BlockPredicate,
    },
    Multiface(Box<super::features_extra::MultifaceConfig>),
    HugeFungus(Box<super::features_extra::FungusConfig>),
    EndSpikes,
    /// `end_island`: un montón de piedra del End que se estrecha hacia abajo.
    EndIsland,
    /// `chorus_plant`: un coral si debajo hay un bloque que lo sostiene.
    ChorusPlant,
    /// `end_gateway`. El destino no se guarda: no hay entidad de portal.
    EndGateway {
        exit: Option<Pos>,
        exact: bool,
    },
    FallenTree(Box<super::features_extra::FallenTreeConfig>),
    Template(Vec<(super::template::TemplateEntry, i32)>),
    Unsupported(String),
}

/// La configuración de una geoda (`GeodeFeature` y sus ajustes de capas y grieta).
#[derive(Debug)]
pub struct GeodeConfig {
    pub filling: StateProvider,
    pub inner: StateProvider,
    pub alternate_inner: StateProvider,
    pub middle: StateProvider,
    pub outer: StateProvider,
    pub inner_placements: Vec<i32>,
    pub cannot_replace: BlockSet,
    pub invalid_blocks: BlockSet,
    pub layers: [f64; 4],
    pub crack_chance: f64,
    pub base_crack_size: f64,
    pub crack_point_offset: i32,
    pub potential_placements_chance: f64,
    pub alternate_chance: f64,
    pub placements_require_alternate: bool,
    pub outer_wall_distance: IntProvider,
    pub distribution_points: IntProvider,
    pub point_offset: IntProvider,
    pub min_gen_offset: i32,
    pub max_gen_offset: i32,
    pub noise_multiplier: f64,
    pub invalid_threshold: i32,
}

/// `FeaturePlacer.place`: aplica los modificadores en profundidad (todas las salidas de
/// un modificador se calculan antes de bajar al siguiente, como la pila de vanilla) y
/// coloca la característica en cada posición final.
pub fn place_placed(
    ctx: &mut Ctx<'_, '_>,
    placed: &PlacedFeature,
    origin: Pos,
    top_level: bool,
) -> bool {
    apply_from(ctx, placed, 0, origin, top_level)
}

fn apply_from(
    ctx: &mut Ctx<'_, '_>,
    placed: &PlacedFeature,
    index: usize,
    pos: Pos,
    top_level: bool,
) -> bool {
    let Some(modifier) = placed.placement.get(index) else {
        return place_feature(ctx, &placed.feature, pos);
    };
    let outputs = modify(ctx, modifier, pos, placed, top_level);
    let mut any = false;
    for output in outputs {
        any |= apply_from(ctx, placed, index + 1, output, top_level);
    }
    any
}

fn modify(
    ctx: &mut Ctx<'_, '_>,
    modifier: &Placement,
    pos: Pos,
    placed: &PlacedFeature,
    top_level: bool,
) -> Vec<Pos> {
    let (x, y, z) = pos;
    let keep = |ok: bool| if ok { vec![pos] } else { Vec::new() };
    match modifier {
        Placement::Count(count) => vec![pos; count.sample(ctx.random).max(0) as usize],
        Placement::InSquare => {
            let dx = ctx.random.next_int_bounded(16);
            let dz = ctx.random.next_int_bounded(16);
            vec![(x + dx, y, z + dz)]
        }
        Placement::HeightRange(provider) => {
            let min_y = ctx.region.min_y();
            let height = ctx.region.height();
            vec![(x, provider.sample(ctx.random, min_y, height), z)]
        }
        Placement::Heightmap(kind) => {
            let height = ctx.region.height_at(*kind, x, z);
            keep(height > ctx.region.min_y())
                .into_iter()
                .map(|_| (x, height, z))
                .collect()
        }
        Placement::Biome => {
            if !top_level {
                return vec![pos];
            }
            let biome = ctx.region.biome(x, z).to_owned();
            keep(ctx.library.biome_has_feature(&biome, &placed.id))
        }
        Placement::Filter(predicate) => keep(predicate.test(ctx, x, y, z)),
        Placement::Offset(dx, dy, dz) => {
            let ox = dx.sample(ctx.random);
            let oy = dy.sample(ctx.random);
            let oz = dz.sample(ctx.random);
            vec![(x + ox, y + oy, z + oz)]
        }
        Placement::Rarity(chance) => keep(ctx.random.next_float() < 1.0 / *chance as f32),
        Placement::RandomChance(chance) => keep(ctx.random.next_float() < *chance),
        Placement::SurfaceWaterDepth(max) => {
            let floor = ctx.region.height_at(HeightmapKind::OceanFloor, x, z);
            let surface = ctx.region.height_at(HeightmapKind::WorldSurface, x, z);
            keep(surface - floor <= *max)
        }
        Placement::EnvironmentScan {
            direction,
            target,
            allowed,
            max_steps,
        } => {
            let mut cursor = pos;
            if !allowed.test(ctx, cursor.0, cursor.1, cursor.2) {
                return Vec::new();
            }
            for _ in 0..*max_steps {
                if target.test(ctx, cursor.0, cursor.1, cursor.2) {
                    return vec![cursor];
                }
                cursor = (
                    cursor.0 + direction.0,
                    cursor.1 + direction.1,
                    cursor.2 + direction.2,
                );
                if ctx.region.outside_build_height(cursor.1) {
                    return Vec::new();
                }
                if !allowed.test(ctx, cursor.0, cursor.1, cursor.2) {
                    break;
                }
            }
            if target.test(ctx, cursor.0, cursor.1, cursor.2) {
                vec![cursor]
            } else {
                Vec::new()
            }
        }
        Placement::CountOnEveryLayer(count) => {
            let mut out = Vec::new();
            let mut layer = 0;
            loop {
                let mut found = false;
                let tries = count.sample(ctx.random);
                for _ in 0..tries {
                    let px = ctx.random.next_int_bounded(16) + x;
                    let pz = ctx.random.next_int_bounded(16) + z;
                    let start = ctx.region.height_at(HeightmapKind::MotionBlocking, px, pz);
                    if let Some(py) = on_ground_layer(ctx, px, start, pz, layer) {
                        out.push((px, py, pz));
                        found = true;
                    }
                }
                layer += 1;
                if !found {
                    break;
                }
            }
            out
        }
        Placement::NoiseThresholdCount {
            level,
            below,
            above,
        } => {
            let noise = super::noise::biome_info(f64::from(x) / 200.0, f64::from(z) / 200.0);
            let count = if noise < *level { *below } else { *above };
            vec![pos; count.max(0) as usize]
        }
        Placement::NoiseBasedCount {
            ratio,
            factor,
            offset,
        } => {
            let noise = super::noise::biome_info(f64::from(x) / factor, f64::from(z) / factor);
            let count = ((noise + offset) * f64::from(*ratio)).ceil() as i32;
            vec![pos; count.max(0) as usize]
        }
        Placement::SurfaceRelativeThreshold(kind, min, max) => {
            let surface = i64::from(ctx.region.height_at(*kind, x, z));
            let y = i64::from(y);
            keep(surface + i64::from(*min) <= y && y <= surface + i64::from(*max))
        }
        Placement::RandomlySelected(options) => {
            if options.is_empty() {
                return Vec::new();
            }
            let index = ctx.random.next_int_bounded(options.len() as i32) as usize;
            modify(ctx, &options[index], pos, placed, top_level)
        }
        Placement::Fixed(positions) => positions
            .iter()
            .filter(|p| {
                p.0.div_euclid(16) == x.div_euclid(16) && p.2.div_euclid(16) == z.div_euclid(16)
            })
            .copied()
            .collect(),
    }
}
include!("features/on_ground_layer_to_place_feature.rs");
