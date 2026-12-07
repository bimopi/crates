//! Entidades de bloque con inventario: cofres, barriles, cajas de shulker, hornos,
//! tolvas, dispensadores, soltadores y soportes de pociones.
//!
//! Se guardan en `block-entities.txt`, un archivo nuevo: `world-overrides.txt` no
//! cambia. Una línea por entidad, `x y z tipo campo=valor;...`, con las casillas en
//! el formato de texto de los componentes (sin espacios). Las del overworld no
//! llevan dimensión. Las del Nether y el End añaden `dim=the_nether` o
//! `dim=the_end`, un campo que las versiones anteriores ignoran. Una línea sin
//! `dim` sigue siendo del overworld.

use std::collections::HashMap;

use super::super::block_coord::BlockCoord;
use super::super::components::text_format;
use super::super::crafting::{CookingKind, Recipes};
use super::super::dimensions::Dimension;
use super::super::item_stack::ItemStack;
use super::brewing;

pub const FORMAT_HEADER: &str = "#be1";
/// Espera de una tolva tras mover un objeto (`HopperBlockEntity.MOVE_ITEM_SPEED`).
pub const HOPPER_COOLDOWN: i32 = 8;
/// Tics de una destilación y usos de un polvo de blaze.
pub const BREWING_TIME: i32 = 400;
pub const BLAZE_POWDER_USES: i32 = 20;

/// Qué bloque con inventario es.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerBlock {
    Chest,
    TrappedChest,
    Barrel,
    ShulkerBox,
    Furnace(CookingKind),
    Hopper,
    Dispenser,
    Dropper,
    Brewing,
}

impl ContainerBlock {
    /// El tipo de entidad que va con el bloque, por su nombre (`chest`, `red_shulker_box`...).
    pub fn for_block(name: &str) -> Option<Self> {
        Some(match name {
            "chest" => Self::Chest,
            "trapped_chest" => Self::TrappedChest,
            "barrel" => Self::Barrel,
            "furnace" => Self::Furnace(CookingKind::Smelting),
            "blast_furnace" => Self::Furnace(CookingKind::Blasting),
            "smoker" => Self::Furnace(CookingKind::Smoking),
            "hopper" => Self::Hopper,
            "dispenser" => Self::Dispenser,
            "dropper" => Self::Dropper,
            "brewing_stand" => Self::Brewing,
            name if name.ends_with("shulker_box") => Self::ShulkerBox,
            _ => return None,
        })
    }

    pub fn size(self) -> usize {
        match self {
            Self::Chest | Self::TrappedChest | Self::Barrel | Self::ShulkerBox => 27,
            Self::Furnace(_) => 3,
            Self::Hopper | Self::Brewing => 5,
            Self::Dispenser | Self::Dropper => 9,
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Self::Chest => "chest",
            Self::TrappedChest => "trapped_chest",
            Self::Barrel => "barrel",
            Self::ShulkerBox => "shulker_box",
            Self::Furnace(CookingKind::Smelting) => "furnace",
            Self::Furnace(CookingKind::Blasting) => "blast_furnace",
            Self::Furnace(CookingKind::Smoking) => "smoker",
            Self::Furnace(CookingKind::Campfire) => "campfire",
            Self::Hopper => "hopper",
            Self::Dispenser => "dispenser",
            Self::Dropper => "dropper",
            Self::Brewing => "brewing_stand",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "shulker_box" => Some(Self::ShulkerBox),
            "campfire" => Some(Self::Furnace(CookingKind::Campfire)),
            other => Self::for_block(other),
        }
    }
}

/// Estado del horno (`AbstractFurnaceBlockEntity`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FurnaceState {
    pub lit_time: i32,
    pub lit_duration: i32,
    pub cooking_progress: i32,
    pub cooking_total: i32,
    /// Experiencia acumulada de lo cocinado, que se da al sacar el resultado.
    pub stored_xp: f32,
}

/// Estado del soporte de pociones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BrewingState {
    pub brew_time: i32,
    pub fuel: i32,
    /// Ingrediente con el que empezó la destilación.
    pub ingredient: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockEntity {
    pub kind: ContainerBlock,
    pub items: Vec<ItemStack>,
    /// Tabla de botín sin abrir todavía (`LootTable` + semilla), como los cofres de estructuras.
    pub loot_table: Option<(String, i64)>,
    pub furnace: FurnaceState,
    pub brewing: BrewingState,
    pub hopper_cooldown: i32,
    /// Jugadores con el menú abierto (para la tapa del cofre).
    pub viewers: i32,
}

impl BlockEntity {
    pub fn new(kind: ContainerBlock) -> Self {
        Self {
            kind,
            items: vec![ItemStack::empty(); kind.size()],
            loot_table: None,
            furnace: FurnaceState::default(),
            brewing: BrewingState::default(),
            hopper_cooldown: 0,
            viewers: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.iter().all(|stack| stack.is_empty())
    }

    /// `isLit` del horno.
    pub fn is_lit(&self) -> bool {
        self.furnace.lit_time > 0
    }

    /// Valores de `ContainerSetData` del horno o del soporte.
    pub fn data_slots(&self) -> Vec<i32> {
        match self.kind {
            ContainerBlock::Furnace(_) => vec![
                self.furnace.lit_time,
                self.furnace.lit_duration,
                self.furnace.cooking_progress,
                self.furnace.cooking_total,
            ],
            ContainerBlock::Brewing => vec![
                self.brewing.brew_time,
                self.brewing.fuel,
                BREWING_TIME,
                BLAZE_POWDER_USES,
            ],
            _ => Vec::new(),
        }
    }
}

/// Lo que pasó en el tic de un horno.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FurnaceTick {
    pub changed: bool,
    /// El horno se encendió (`Some(true)`) o se apagó (`Some(false)`): cambia el bloque.
    pub lit_changed: Option<bool>,
}

/// `AbstractFurnaceBlockEntity.getBurnDuration`: los hornos rápidos queman el doble.
pub fn burn_duration(kind: CookingKind, fuel: ItemStack) -> i32 {
    if fuel.is_empty() {
        return 0;
    }
    let base = fuel.properties().fuel;
    match kind {
        CookingKind::Blasting | CookingKind::Smoking => base / 2,
        _ => base,
    }
}

/// `getTotalCookTime`: el alto horno y el ahumador cuecen al doble de velocidad
/// (`cooking/fast_speed_multiplier`), así que sus recetas de 200 tics tardan 100.
pub fn cook_time(kind: CookingKind, recipe_time: i32) -> i32 {
    match kind {
        CookingKind::Blasting | CookingKind::Smoking => (recipe_time + 1) / 2,
        _ => recipe_time,
    }
}

/// `canBurn`: hay receta y el resultado cabe en la salida.
fn can_burn(result: ItemStack, output: ItemStack) -> bool {
    if result.is_empty() {
        return false;
    }
    if output.is_empty() {
        return true;
    }
    if !output.same_item_components(result) {
        return false;
    }
    output.count + result.count <= 99.min(output.max_stack_size())
}

/// Un tic de horno (`AbstractFurnaceBlockEntity.serverTick`).
pub fn tick_furnace(entity: &mut BlockEntity, kind: CookingKind, recipes: &Recipes) -> FurnaceTick {
    let mut tick = FurnaceTick::default();
    let was_lit = entity.is_lit();
    let state = &mut entity.furnace;
    if state.lit_time > 0 {
        state.lit_time -= 1;
    }
    let input = entity.items[0];
    let fuel = entity.items[1];
    let recipe = if input.is_empty() {
        None
    } else {
        recipes.find_cooking(kind, input)
    };
    if state.lit_time > 0 || (!fuel.is_empty() && !input.is_empty()) {
        let burnable = recipe
            .as_ref()
            .is_some_and(|(_, result, _, _)| can_burn(*result, entity.items[2]));
        if state.lit_time <= 0 && burnable {
            state.lit_time = burn_duration(kind, fuel);
            state.lit_duration = state.lit_time;
            if state.lit_time > 0 {
                tick.changed = true;
                let remainder = fuel
                    .properties()
                    .remainder
                    .and_then(mc_registry::domain::item_registry::item_id);
                let left = fuel.shrink(1);
                entity.items[1] = match (left.is_empty(), remainder) {
                    (true, Some(remainder)) => ItemStack::one(remainder),
                    _ => left,
                };
            }
        }
        if state.lit_time > 0 && burnable {
            let (_, result, experience, time) = recipe.unwrap_or((0, ItemStack::empty(), 0.0, 200));
            state.cooking_total = cook_time(kind, time);
            state.cooking_progress += 1;
            if state.cooking_progress >= state.cooking_total {
                state.cooking_progress = 0;
                let output = entity.items[2];
                entity.items[2] = if output.is_empty() {
                    result
                } else {
                    output.with_count(output.count + result.count)
                };
                // La esponja mojada deja un cubo de agua si había un cubo vacío de combustible.
                if mc_registry::domain::item_registry::item_name(input.item_id)
                    == Some("wet_sponge")
                    && entity.items[1].count == 1
                    && mc_registry::domain::item_registry::item_name(entity.items[1].item_id)
                        == Some("bucket")
                {
                    if let Some(water) = mc_registry::domain::item_registry::item_id("water_bucket")
                    {
                        entity.items[1] = ItemStack::one(water);
                    }
                }
                entity.items[0] = input.shrink(1);
                state.stored_xp += experience;
            }
            tick.changed = true;
        } else if state.cooking_progress != 0 {
            state.cooking_progress = 0;
            tick.changed = true;
        }
    } else if state.lit_time <= 0 && state.cooking_progress > 0 {
        state.cooking_progress = (state.cooking_progress - 2).clamp(0, state.cooking_total.max(0));
        tick.changed = true;
    }
    if was_lit != entity.is_lit() {
        tick.lit_changed = Some(entity.is_lit());
        tick.changed = true;
    }
    tick
}

/// Casillas que una tolva puede meter por una cara (`WorldlyContainer.getSlotsForFace`).
/// `from_above` es meter desde arriba; si no, desde un lado.
fn insert_slots(kind: ContainerBlock, from_above: bool, stack: ItemStack) -> Vec<usize> {
    match kind {
        ContainerBlock::Furnace(_) => {
            if from_above {
                vec![0]
            } else if stack.properties().fuel > 0
                || mc_registry::domain::item_registry::item_name(stack.item_id) == Some("bucket")
            {
                vec![1]
            } else {
                Vec::new()
            }
        }
        ContainerBlock::Brewing => {
            if from_above {
                vec![3]
            } else {
                vec![0, 1, 2, 4]
            }
        }
        ContainerBlock::ShulkerBox => {
            let name = mc_registry::domain::item_registry::item_name(stack.item_id).unwrap_or("");
            if name.ends_with("shulker_box") {
                Vec::new()
            } else {
                (0..27).collect()
            }
        }
        other => (0..other.size()).collect(),
    }
}

/// Casillas de las que una tolva de debajo puede sacar.
fn extract_slots(entity: &BlockEntity) -> Vec<usize> {
    match entity.kind {
        // Por abajo: el resultado y un cubo vacío del combustible.
        ContainerBlock::Furnace(_) => {
            let mut slots = vec![2];
            if mc_registry::domain::item_registry::item_name(entity.items[1].item_id)
                == Some("bucket")
            {
                slots.push(1);
            }
            slots
        }
        ContainerBlock::Brewing => {
            // Solo pociones ya terminadas (sin destilación en curso).
            if entity.brewing.brew_time > 0 {
                Vec::new()
            } else {
                vec![0, 1, 2]
            }
        }
        other => (0..other.size()).collect(),
    }
}

/// `HopperBlockEntity.addItem` de un objeto: lo mete en la primera casilla que lo admita.
fn insert_one(entity: &mut BlockEntity, stack: ItemStack, from_above: bool) -> bool {
    let one = stack.with_count(1);
    for slot in insert_slots(entity.kind, from_above, stack) {
        let current = entity.items[slot];
        if matches!(entity.kind, ContainerBlock::Brewing) && slot <= 2 && !current.is_empty() {
            continue;
        }
        if matches!(entity.kind, ContainerBlock::Brewing) && !brewing::accepts(slot, stack) {
            continue;
        }
        // `AbstractFurnaceBlockEntity.canPlaceItem`: solo un cubo vacío en la casilla de combustible.
        if matches!(entity.kind, ContainerBlock::Furnace(_))
            && slot == 1
            && mc_registry::domain::item_registry::item_name(stack.item_id) == Some("bucket")
            && !current.is_empty()
        {
            continue;
        }
        if current.is_empty() {
            entity.items[slot] = one;
            return true;
        }
        if current.same_item_components(one) && current.count < 99.min(current.max_stack_size()) {
            entity.items[slot] = current.with_count(current.count + 1);
            return true;
        }
    }
    false
}

/// Cara a la que mira una tolva: desplazamiento del bloque destino.
pub fn facing_offset(facing: &str) -> (i32, i32, i32) {
    match facing {
        "north" => (0, 0, -1),
        "south" => (0, 0, 1),
        "west" => (-1, 0, 0),
        "east" => (1, 0, 0),
        "up" => (0, 1, 0),
        _ => (0, -1, 0),
    }
}

/// Todas las entidades de bloque, separadas por dimensión: la misma coordenada en
/// el overworld y en el Nether son dos cofres distintos.
#[derive(Debug, Clone, Default)]
pub struct BlockEntities {
    map: HashMap<(Dimension, BlockCoord), BlockEntity>,
    dirty: bool,
}
include!("block_entities/dimension_token_to_parse.rs");
include!("block_entities/id_to_the_file_format_round.rs");
