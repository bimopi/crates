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
    /// `TreeFeature.place`.
    pub fn place(&self, ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
        let mut placed = Placed::default();
        if !self.do_place(ctx, origin, &mut placed)
            || (placed.trunks.is_empty() && placed.foliage.is_empty())
        {
            return false;
        }
        let mut logs: Vec<Pos> = placed.trunks.iter().copied().collect();
        let mut leaves: Vec<Pos> = placed.foliage.iter().copied().collect();
        logs.sort_by_key(|pos| (pos.1, pos.0, pos.2));
        leaves.sort_by_key(|pos| (pos.1, pos.0, pos.2));
        for decorator in &self.decorators {
            self.decorate(ctx, decorator, &logs, &leaves, &mut placed);
        }
        update_leaves(ctx, &placed);
        true
    }

    fn do_place(&self, ctx: &mut Ctx<'_, '_>, origin: Pos, placed: &mut Placed) -> bool {
        let tree_height = self.trunk_placer.base_height
            + ctx.random.next_int_bounded(self.trunk_placer.rand_a + 1)
            + ctx.random.next_int_bounded(self.trunk_placer.rand_b + 1);
        let foliage_height = self.foliage_height(ctx, tree_height);
        let trunk_height = tree_height - foliage_height;
        let leaf_radius = self.foliage_radius(ctx, trunk_height);
        let min_y = origin.1;
        let max_y = origin.1 + tree_height + 1;
        if min_y < ctx.region.min_y() + 1 || max_y > ctx.region.top_y() {
            return false;
        }
        let min_clipped = match self.minimum_size {
            FeatureSize::Two { min_clipped, .. } | FeatureSize::Three { min_clipped, .. } => {
                min_clipped
            }
        };
        let clipped = self.max_free_tree_height(ctx, tree_height, origin);
        if clipped < tree_height && !min_clipped.is_some_and(|min| clipped >= min) {
            return false;
        }
        let attachments = self.place_trunk(ctx, clipped, origin, placed);
        for attachment in attachments {
            self.create_foliage(ctx, attachment, foliage_height, leaf_radius, placed);
        }
        true
    }

    fn size_at_height(&self, tree_height: i32, y: i32) -> i32 {
        match self.minimum_size {
            FeatureSize::Two {
                limit,
                lower,
                upper,
                ..
            } => {
                if y < limit {
                    lower
                } else {
                    upper
                }
            }
            FeatureSize::Three {
                limit,
                upper_limit,
                lower,
                middle,
                upper,
                ..
            } => {
                if y < limit {
                    lower
                } else if y >= tree_height - upper_limit {
                    upper
                } else {
                    middle
                }
            }
        }
    }

    fn max_free_tree_height(&self, ctx: &Ctx<'_, '_>, max_height: i32, origin: Pos) -> i32 {
        for y in 0..=max_height + 1 {
            let r = self.size_at_height(max_height, y);
            for x in -r..=r {
                for z in -r..=r {
                    let pos = (origin.0 + x, origin.1 + y, origin.2 + z);
                    let vine = !self.ignore_vines
                        && ctx
                            .blocks
                            .is(ctx.get(pos.0, pos.1, pos.2), "minecraft:vine");
                    if !is_free(ctx, pos) || vine {
                        return y - 2;
                    }
                }
            }
        }
        max_height
    }

    // ---- tronco -----------------------------------------------------------

    fn place_below_trunk(&self, ctx: &mut Ctx<'_, '_>, pos: Pos, placed: &mut Placed) {
        if let Some(provider) = &self.below_trunk {
            if let Some(state) = provider.state(ctx, pos.0, pos.1, pos.2) {
                ctx.set(pos.0, pos.1, pos.2, state);
                placed.trunks.insert(pos);
            }
        }
    }

    fn place_log_axis(
        &self,
        ctx: &mut Ctx<'_, '_>,
        pos: Pos,
        axis: Option<&str>,
        placed: &mut Placed,
    ) -> bool {
        if !valid_tree_pos(ctx, pos) {
            return false;
        }
        let Some(mut state) = self.trunk.state(ctx, pos.0, pos.1, pos.2) else {
            return false;
        };
        if let Some(axis) = axis {
            state = ctx
                .blocks
                .with_property(state, "axis", axis)
                .unwrap_or(state);
        }
        ctx.set(pos.0, pos.1, pos.2, state);
        placed.trunks.insert(pos);
        true
    }

    fn place_log(&self, ctx: &mut Ctx<'_, '_>, pos: Pos, placed: &mut Placed) -> bool {
        self.place_log_axis(ctx, pos, None, placed)
    }

    fn place_log_if_free(&self, ctx: &mut Ctx<'_, '_>, pos: Pos, placed: &mut Placed) {
        if is_free(ctx, pos) {
            self.place_log(ctx, pos, placed);
        }
    }

    fn place_trunk(
        &self,
        ctx: &mut Ctx<'_, '_>,
        height: i32,
        origin: Pos,
        placed: &mut Placed,
    ) -> Vec<Attachment> {
        let below = (origin.0, origin.1 - 1, origin.2);
        match &self.trunk_placer.kind {
            TrunkKind::Straight => {
                self.place_below_trunk(ctx, below, placed);
                for y in 0..height {
                    self.place_log(ctx, (origin.0, origin.1 + y, origin.2), placed);
                }
                vec![Attachment::new(
                    (origin.0, origin.1 + height, origin.2),
                    0,
                    false,
                )]
            }
            TrunkKind::Forking => self.forking_trunk(ctx, height, origin, placed),
            TrunkKind::Giant => self.giant_trunk(ctx, height, origin, placed),
            TrunkKind::MegaJungle => {
                let mut attachments = self.giant_trunk(ctx, height, origin, placed);
                let mut branch = height - 2 - ctx.random.next_int_bounded(4);
                while branch > height / 2 {
                    let angle = ctx.random.next_float() * std::f32::consts::TAU;
                    let (mut bx, mut bz) = (0, 0);
                    for b in 0..5 {
                        bx = (1.5 + angle.cos() * b as f32) as i32;
                        bz = (1.5 + angle.sin() * b as f32) as i32;
                        self.place_log(
                            ctx,
                            (origin.0 + bx, origin.1 + branch - 3 + b / 2, origin.2 + bz),
                            placed,
                        );
                    }
                    attachments.push(Attachment::new(
                        (origin.0 + bx, origin.1 + branch, origin.2 + bz),
                        -2,
                        false,
                    ));
                    branch -= 2 + ctx.random.next_int_bounded(4);
                }
                attachments
            }
            TrunkKind::DarkOak => self.dark_oak_trunk(ctx, height, origin, placed),
            TrunkKind::Fancy => self.fancy_trunk(ctx, height, origin, placed),
            TrunkKind::Bending {
                min_height_for_leaves,
                bend_length,
            } => {
                let direction = HORIZONTAL[ctx.random.next_int_bounded(4) as usize];
                let log_height = height - 1;
                let mut pos = origin;
                self.place_below_trunk(ctx, below, placed);
                let mut points = Vec::new();
                for i in 0..=log_height {
                    if i + 1 >= log_height + ctx.random.next_int_bounded(2) {
                        pos = (pos.0 + direction.0, pos.1, pos.2 + direction.1);
                    }
                    if valid_tree_pos(ctx, pos) {
                        self.place_log(ctx, pos, placed);
                    }
                    if i >= *min_height_for_leaves {
                        points.push(Attachment::new(pos, 0, false));
                    }
                    pos.1 += 1;
                }
                let length = bend_length.sample(ctx.random);
                for _ in 0..=length {
                    if valid_tree_pos(ctx, pos) {
                        self.place_log(ctx, pos, placed);
                    }
                    points.push(Attachment::new(pos, 0, false));
                    pos = (pos.0 + direction.0, pos.1, pos.2 + direction.1);
                }
                points
            }
        }
    }

    fn forking_trunk(
        &self,
        ctx: &mut Ctx<'_, '_>,
        height: i32,
        origin: Pos,
        placed: &mut Placed,
    ) -> Vec<Attachment> {
        self.place_below_trunk(ctx, (origin.0, origin.1 - 1, origin.2), placed);
        let mut attachments = Vec::new();
        let lean = HORIZONTAL[ctx.random.next_int_bounded(4) as usize];
        let lean_height = height - ctx.random.next_int_bounded(4) - 1;
        let mut lean_steps = 3 - ctx.random.next_int_bounded(3);
        let (mut tx, mut tz) = (origin.0, origin.2);
        let mut top = None;
        for yo in 0..height {
            let yy = origin.1 + yo;
            if yo >= lean_height && lean_steps > 0 {
                tx += lean.0;
                tz += lean.1;
                lean_steps -= 1;
            }
            if self.place_log(ctx, (tx, yy, tz), placed) {
                top = Some(yy + 1);
            }
        }
        if let Some(y) = top {
            attachments.push(Attachment::new((tx, y, tz), 1, false));
        }
        let (mut tx, mut tz) = (origin.0, origin.2);
        let branch = HORIZONTAL[ctx.random.next_int_bounded(4) as usize];
        if branch != lean {
            let branch_pos = lean_height - ctx.random.next_int_bounded(2) - 1;
            let mut steps = 1 + ctx.random.next_int_bounded(3);
            let mut top = None;
            let mut yo = branch_pos;
            while yo < height && steps > 0 {
                if yo >= 1 {
                    let yy = origin.1 + yo;
                    tx += branch.0;
                    tz += branch.1;
                    if self.place_log(ctx, (tx, yy, tz), placed) {
                        top = Some(yy + 1);
                    }
                }
                yo += 1;
                steps -= 1;
            }
            if let Some(y) = top {
                attachments.push(Attachment::new((tx, y, tz), 0, false));
            }
        }
        attachments
    }

    fn giant_trunk(
        &self,
        ctx: &mut Ctx<'_, '_>,
        height: i32,
        origin: Pos,
        placed: &mut Placed,
    ) -> Vec<Attachment> {
        let below = (origin.0, origin.1 - 1, origin.2);
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            self.place_below_trunk(ctx, (below.0 + dx, below.1, below.2 + dz), placed);
        }
        for hh in 0..height {
            self.place_log_if_free(ctx, (origin.0, origin.1 + hh, origin.2), placed);
            if hh < height - 1 {
                self.place_log_if_free(ctx, (origin.0 + 1, origin.1 + hh, origin.2), placed);
                self.place_log_if_free(ctx, (origin.0 + 1, origin.1 + hh, origin.2 + 1), placed);
                self.place_log_if_free(ctx, (origin.0, origin.1 + hh, origin.2 + 1), placed);
            }
        }
        vec![Attachment::new(
            (origin.0, origin.1 + height, origin.2),
            0,
            true,
        )]
    }

    fn dark_oak_trunk(
        &self,
        ctx: &mut Ctx<'_, '_>,
        height: i32,
        origin: Pos,
        placed: &mut Placed,
    ) -> Vec<Attachment> {
        let below = (origin.0, origin.1 - 1, origin.2);
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            self.place_below_trunk(ctx, (below.0 + dx, below.1, below.2 + dz), placed);
        }
        let lean = HORIZONTAL[ctx.random.next_int_bounded(4) as usize];
        let lean_height = height - ctx.random.next_int_bounded(4);
        let mut lean_steps = 2 - ctx.random.next_int_bounded(3);
        let (x, y, z) = origin;
        let (mut tx, mut tz) = (x, z);
        let ey = y + height - 1;
        for dy in 0..height {
            if dy >= lean_height && lean_steps > 0 {
                tx += lean.0;
                tz += lean.1;
                lean_steps -= 1;
            }
            let pos = (tx, y + dy, tz);
            if is_air_or_leaves(ctx, pos) {
                for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    self.place_log(ctx, (pos.0 + dx, pos.1, pos.2 + dz), placed);
                }
            }
        }
        let mut attachments = vec![Attachment::new((tx, ey, tz), 0, true)];
        for ox in -1..=2 {
            for oz in -1..=2 {
                if (!(0..=1).contains(&ox) || !(0..=1).contains(&oz))
                    && ctx.random.next_int_bounded(3) == 0
                {
                    let length = ctx.random.next_int_bounded(3) + 2;
                    for branch_y in 0..length {
                        self.place_log(ctx, (x + ox, ey - branch_y - 1, z + oz), placed);
                    }
                    attachments.push(Attachment::new((x + ox, ey, z + oz), 0, false));
                }
            }
        }
        attachments
    }

    fn fancy_trunk(
        &self,
        ctx: &mut Ctx<'_, '_>,
        tree_height: i32,
        origin: Pos,
        placed: &mut Placed,
    ) -> Vec<Attachment> {
        let height = tree_height + 2;
        let trunk_height = (f64::from(height) * 0.618).floor() as i32;
        self.place_below_trunk(ctx, (origin.0, origin.1 - 1, origin.2), placed);
        let clusters_per_y = 1.min((1.382 + (f64::from(height) / 13.0).powi(2)).floor() as i32);
        let trunk_top = origin.1 + trunk_height;
        let mut relative_y = height - 5;
        let mut coords: Vec<(Pos, i32)> =
            vec![((origin.0, origin.1 + relative_y, origin.2), trunk_top)];
        while relative_y >= 0 {
            let shape = tree_shape(height, relative_y);
            if shape >= 0.0 {
                for _ in 0..clusters_per_y {
                    let radius = f64::from(shape) * (f64::from(ctx.random.next_float()) + 0.328);
                    let angle = f64::from(ctx.random.next_float() * 2.0) * std::f64::consts::PI;
                    let x = radius * angle.sin() + 0.5;
                    let z = radius * angle.cos() + 0.5;
                    let start = (
                        origin.0 + x.floor() as i32,
                        origin.1 + relative_y - 1,
                        origin.2 + z.floor() as i32,
                    );
                    let end = (start.0, start.1 + 5, start.2);
                    if self.make_limb(ctx, start, end, false, placed) {
                        let dx = origin.0 - start.0;
                        let dz = origin.2 - start.2;
                        let branch_height =
                            f64::from(start.1) - f64::from(dx * dx + dz * dz).sqrt() * 0.381;
                        let branch_top = if branch_height > f64::from(trunk_top) {
                            trunk_top
                        } else {
                            branch_height as i32
                        };
                        let base = (origin.0, branch_top, origin.2);
                        if self.make_limb(ctx, base, start, false, placed) {
                            coords.push((start, base.1));
                        }
                    }
                }
            }
            relative_y -= 1;
        }
        self.make_limb(
            ctx,
            origin,
            (origin.0, origin.1 + trunk_height, origin.2),
            true,
            placed,
        );
        let trim = |local_y: i32| f64::from(local_y) >= f64::from(height) * 0.2;
        for (end, branch_base) in &coords {
            let base = (origin.0, *branch_base, origin.2);
            if base != *end && trim(branch_base - origin.1) {
                self.make_limb(ctx, base, *end, true, placed);
            }
        }
        coords
            .iter()
            .filter(|(_, base)| trim(base - origin.1))
            .map(|(pos, _)| Attachment::new(*pos, 0, false))
            .collect()
    }

    fn make_limb(
        &self,
        ctx: &mut Ctx<'_, '_>,
        start: Pos,
        end: Pos,
        place: bool,
        placed: &mut Placed,
    ) -> bool {
        if !place && start == end {
            return true;
        }
        let delta = (end.0 - start.0, end.1 - start.1, end.2 - start.2);
        let steps = delta.0.abs().max(delta.1.abs()).max(delta.2.abs());
        if steps == 0 {
            if place {
                self.place_log_axis(ctx, start, Some("y"), placed);
            }
            return true;
        }
        let (dx, dy, dz) = (
            delta.0 as f32 / steps as f32,
            delta.1 as f32 / steps as f32,
            delta.2 as f32 / steps as f32,
        );
        for i in 0..=steps {
            let pos = (
                start.0 + (0.5 + i as f32 * dx).floor() as i32,
                start.1 + (0.5 + i as f32 * dy).floor() as i32,
                start.2 + (0.5 + i as f32 * dz).floor() as i32,
            );
            if place {
                let xdiff = (pos.0 - start.0).abs();
                let zdiff = (pos.2 - start.2).abs();
                let max = xdiff.max(zdiff);
                let axis = if max > 0 {
                    if xdiff == max {
                        "x"
                    } else {
                        "z"
                    }
                } else {
                    "y"
                };
                self.place_log_axis(ctx, pos, Some(axis), placed);
            } else if !is_free(ctx, pos) {
                return false;
            }
        }
        true
    }

    // ---- copa -------------------------------------------------------------

    fn foliage_height(&self, ctx: &mut Ctx<'_, '_>, tree_height: i32) -> i32 {
        match &self.foliage_placer.kind {
            FoliageKind::Blob(height)
            | FoliageKind::Fancy(height)
            | FoliageKind::Bush(height)
            | FoliageKind::MegaJungle(height) => *height,
            FoliageKind::Spruce(trunk_height) => {
                4.max(tree_height - trunk_height.sample(ctx.random))
            }
            FoliageKind::Pine(height)
            | FoliageKind::MegaPine(height)
            | FoliageKind::RandomSpread(height, _)
            | FoliageKind::Cherry(height) => height.sample(ctx.random),
            FoliageKind::Acacia => 0,
            FoliageKind::DarkOak => 4,
        }
    }

    fn foliage_radius(&self, ctx: &mut Ctx<'_, '_>, trunk_height: i32) -> i32 {
        let base = self.foliage_placer.radius.sample(ctx.random);
        match self.foliage_placer.kind {
            FoliageKind::Pine(_) => base + ctx.random.next_int_bounded((trunk_height + 1).max(1)),
            _ => base,
        }
    }

    fn should_skip(
        &self,
        ctx: &mut Ctx<'_, '_>,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> bool {
        match self.foliage_placer.kind {
            FoliageKind::Blob(_) | FoliageKind::Cherry(_) => {
                dx == radius && dz == radius && (ctx.random.next_int_bounded(2) == 0 || y == 0)
            }
            FoliageKind::Spruce(_) | FoliageKind::Pine(_) => {
                dx == radius && dz == radius && radius > 0
            }
            FoliageKind::MegaPine(_) | FoliageKind::MegaJungle(_) => {
                dx + dz >= 7 || dx * dx + dz * dz > radius * radius
            }
            FoliageKind::Acacia => {
                if y == 0 {
                    (dx > 1 || dz > 1) && dx != 0 && dz != 0
                } else {
                    dx == radius && dz == radius && radius > 0
                }
            }
            FoliageKind::Fancy(_) => {
                (dx as f32 + 0.5).powi(2) + (dz as f32 + 0.5).powi(2) > (radius * radius) as f32
            }
            FoliageKind::DarkOak => {
                if y == -1 && !double_trunk {
                    dx == radius && dz == radius
                } else {
                    y == 1 && dx + dz > radius * 2 - 2
                }
            }
            FoliageKind::Bush(_) => {
                dx == radius && dz == radius && ctx.random.next_int_bounded(2) == 0
            }
            FoliageKind::RandomSpread(..) => false,
        }
    }

    fn should_skip_signed(
        &self,
        ctx: &mut Ctx<'_, '_>,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> bool {
        if matches!(self.foliage_placer.kind, FoliageKind::DarkOak)
            && y == 0
            && double_trunk
            && (dx == -radius || dx >= radius)
            && (dz == -radius || dz >= radius)
        {
            return true;
        }
        let (min_dx, min_dz) = if double_trunk {
            (dx.abs().min((dx - 1).abs()), dz.abs().min((dz - 1).abs()))
        } else {
            (dx.abs(), dz.abs())
        };
        self.should_skip(ctx, min_dx, y, min_dz, radius, double_trunk)
    }

    fn place_leaves_row(
        &self,
        ctx: &mut Ctx<'_, '_>,
        origin: Pos,
        radius: i32,
        y: i32,
        double_trunk: bool,
        placed: &mut Placed,
    ) {
        let offset = i32::from(double_trunk);
        for dx in -radius..=radius + offset {
            for dz in -radius..=radius + offset {
                if !self.should_skip_signed(ctx, dx, y, dz, radius, double_trunk) {
                    self.try_place_leaf(ctx, (origin.0 + dx, origin.1 + y, origin.2 + dz), placed);
                }
            }
        }
    }

    /// `FoliagePlacer.tryPlaceLeaf`.
    fn try_place_leaf(&self, ctx: &mut Ctx<'_, '_>, pos: Pos, placed: &mut Placed) -> bool {
        let current = ctx.get(pos.0, pos.1, pos.2);
        let persistent = ctx.blocks.property(current, "persistent") == Some("true");
        if persistent || !valid_tree_pos(ctx, pos) {
            return false;
        }
        let Some(mut state) = self.foliage.state(ctx, pos.0, pos.1, pos.2) else {
            return false;
        };
        if ctx.blocks.property(state, "waterlogged").is_some() {
            let water = if ctx.is_water_source(current) {
                "true"
            } else {
                "false"
            };
            state = ctx
                .blocks
                .with_property(state, "waterlogged", water)
                .unwrap_or(state);
        }
        ctx.set(pos.0, pos.1, pos.2, state);
        placed.foliage.insert(pos);
        true
    }

    fn create_foliage(
        &self,
        ctx: &mut Ctx<'_, '_>,
        at: Attachment,
        foliage_height: i32,
        leaf_radius: i32,
        placed: &mut Placed,
    ) {
        let offset = self.foliage_placer.offset.sample(ctx.random);
        let pos = at.pos;
        let double = at.double_trunk;
        let with_offset = foliage_height + at.height_offset;
        match &self.foliage_placer.kind {
            FoliageKind::Blob(_) | FoliageKind::Cherry(_) => {
                let mut yo = offset;
                while yo >= offset - with_offset {
                    let radius = (leaf_radius + at.radius_offset - 1 - yo / 2).max(0);
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    yo -= 1;
                }
            }
            FoliageKind::Bush(_) => {
                let mut yo = offset;
                while yo >= offset - with_offset {
                    let radius = leaf_radius + at.radius_offset - 1 - yo;
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    yo -= 1;
                }
            }
            FoliageKind::Fancy(_) => {
                let mut yo = offset;
                while yo >= offset - foliage_height {
                    let radius =
                        leaf_radius + i32::from(yo != offset && yo != offset - foliage_height);
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    yo -= 1;
                }
            }
            FoliageKind::Spruce(_) => {
                let mut radius = ctx.random.next_int_bounded(2);
                let (mut max_radius, mut min_radius) = (1, 0);
                let mut yo = offset;
                while yo >= -with_offset {
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    if radius >= max_radius {
                        radius = min_radius;
                        min_radius = 1;
                        max_radius = (max_radius + 1).min(leaf_radius + at.radius_offset);
                    } else {
                        radius += 1;
                    }
                    yo -= 1;
                }
            }
            FoliageKind::Pine(_) => {
                let mut radius = 0;
                let mut yo = offset;
                while yo >= offset - with_offset {
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    if radius >= 1 && yo == offset - with_offset + 1 {
                        radius -= 1;
                    } else if radius < leaf_radius + at.radius_offset {
                        radius += 1;
                    }
                    yo -= 1;
                }
            }
            FoliageKind::MegaPine(_) => {
                let mut previous = 0;
                for yy in (pos.1 - with_offset + offset)..=(pos.1 + offset) {
                    let yo = pos.1 - yy;
                    let smooth = leaf_radius
                        + at.radius_offset
                        + (yo as f32 / with_offset.max(1) as f32 * 3.5).floor() as i32;
                    let jagged = if yo > 0 && smooth == previous && yy & 1 == 0 {
                        smooth + 1
                    } else {
                        smooth
                    };
                    self.place_leaves_row(ctx, (pos.0, yy, pos.2), jagged, 0, double, placed);
                    previous = smooth;
                }
            }
            FoliageKind::Acacia => {
                let top = (pos.0, pos.1 + offset, pos.2);
                self.place_leaves_row(
                    ctx,
                    top,
                    leaf_radius + at.radius_offset,
                    -1 - with_offset,
                    double,
                    placed,
                );
                self.place_leaves_row(ctx, top, leaf_radius - 1, -with_offset, double, placed);
                self.place_leaves_row(
                    ctx,
                    top,
                    leaf_radius + at.radius_offset - 1,
                    0,
                    double,
                    placed,
                );
            }
            FoliageKind::DarkOak => {
                let top = (pos.0, pos.1 + offset, pos.2);
                if double {
                    self.place_leaves_row(ctx, top, leaf_radius + 2, -1, double, placed);
                    self.place_leaves_row(ctx, top, leaf_radius + 3, 0, double, placed);
                    self.place_leaves_row(ctx, top, leaf_radius + 2, 1, double, placed);
                    if ctx.random.next_bool() {
                        self.place_leaves_row(ctx, top, leaf_radius, 2, double, placed);
                    }
                } else {
                    self.place_leaves_row(ctx, top, leaf_radius + 2, -1, double, placed);
                    self.place_leaves_row(ctx, top, leaf_radius + 1, 0, double, placed);
                }
            }
            FoliageKind::MegaJungle(_) => {
                let leaf_height = if double {
                    foliage_height
                } else {
                    1 + ctx.random.next_int_bounded(2)
                } + at.height_offset;
                let mut yo = offset;
                while yo >= offset - leaf_height {
                    let radius = leaf_radius + at.radius_offset + 1 - yo;
                    self.place_leaves_row(ctx, pos, radius, yo, double, placed);
                    yo -= 1;
                }
            }
            FoliageKind::RandomSpread(_, attempts) => {
                for _ in 0..*attempts {
                    let r = leaf_radius.max(1);
                    let h = foliage_height.max(1);
                    let dx = ctx.random.next_int_bounded(r) - ctx.random.next_int_bounded(r);
                    let dy = ctx.random.next_int_bounded(h) - ctx.random.next_int_bounded(h);
                    let dz = ctx.random.next_int_bounded(r) - ctx.random.next_int_bounded(r);
                    self.try_place_leaf(ctx, (pos.0 + dx, pos.1 + dy, pos.2 + dz), placed);
                }
            }
        }
    }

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

fn alter_circle(ctx: &mut Ctx<'_, '_>, provider: &StateProvider, center: Pos, placed: &mut Placed) {
    for xx in -2i32..=2 {
        for zz in -2i32..=2 {
            if xx.abs() == 2 && zz.abs() == 2 {
                continue;
            }
            for dy in (-3..=2).rev() {
                let pos = (center.0 + xx, center.1 + dy, center.2 + zz);
                if let Some(state) = provider.state(ctx, pos.0, pos.1, pos.2) {
                    ctx.set(pos.0, pos.1, pos.2, state);
                    placed.decorations.insert(pos);
                    break;
                }
            }
        }
    }
}

/// `TreeFeature.updateLeaves`: la distancia de cada hoja al tronco más cercano (1–7),
/// para que no se deshagan solas con el tick aleatorio.
fn update_leaves(ctx: &mut Ctx<'_, '_>, placed: &Placed) {
    let mut distance: HashMap<Pos, i32> = HashMap::new();
    let mut frontier: Vec<Pos> = placed.trunks.iter().copied().collect();
    for &pos in &frontier {
        distance.insert(pos, 0);
    }
    for step in 1..7 {
        let mut next = Vec::new();
        for pos in frontier {
            for (dx, dy, dz) in [
                (1, 0, 0),
                (-1, 0, 0),
                (0, 1, 0),
                (0, -1, 0),
                (0, 0, 1),
                (0, 0, -1),
            ] {
                let neighbor = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                if distance.contains_key(&neighbor) || !placed.foliage.contains(&neighbor) {
                    continue;
                }
                distance.insert(neighbor, step);
                next.push(neighbor);
            }
        }
        frontier = next;
    }
    for (pos, step) in distance {
        if step == 0 {
            continue;
        }
        let state = ctx.get(pos.0, pos.1, pos.2);
        if let Some(updated) = ctx
            .blocks
            .with_property(state, "distance", &step.to_string())
        {
            ctx.set(pos.0, pos.1, pos.2, updated);
        }
    }
}

/// `FancyTrunkPlacer.treeShape`.
fn tree_shape(height: i32, y: i32) -> f32 {
    if (y as f32) < height as f32 * 0.3 {
        return -1.0;
    }
    let radius = height as f32 / 2.0;
    let adjacent = radius - y as f32;
    let mut distance = (radius * radius - adjacent * adjacent).sqrt();
    if adjacent == 0.0 {
        distance = radius;
    } else if adjacent.abs() >= radius {
        return 0.0;
    }
    distance * 0.5
}
