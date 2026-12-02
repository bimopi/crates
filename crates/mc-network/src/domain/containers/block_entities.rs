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

impl BlockEntities {
    pub fn get(&self, dimension: Dimension, position: BlockCoord) -> Option<&BlockEntity> {
        self.map.get(&(dimension, position))
    }

    pub fn get_mut(
        &mut self,
        dimension: Dimension,
        position: BlockCoord,
    ) -> Option<&mut BlockEntity> {
        self.dirty = true;
        self.map.get_mut(&(dimension, position))
    }

    /// La entidad de `position` en `dimension`; se crea vacía si no existe o era de otro tipo.
    pub fn get_or_create(
        &mut self,
        dimension: Dimension,
        position: BlockCoord,
        kind: ContainerBlock,
    ) -> &mut BlockEntity {
        self.dirty = true;
        let entry = self
            .map
            .entry((dimension, position))
            .or_insert_with(|| BlockEntity::new(kind));
        if entry.kind != kind {
            *entry = BlockEntity::new(kind);
        }
        entry
    }

    pub fn insert(&mut self, dimension: Dimension, position: BlockCoord, entity: BlockEntity) {
        self.dirty = true;
        self.map.insert((dimension, position), entity);
    }

    pub fn remove(&mut self, dimension: Dimension, position: BlockCoord) -> Option<BlockEntity> {
        let removed = self.map.remove(&(dimension, position));
        if removed.is_some() {
            self.dirty = true;
        }
        removed
    }

    /// Posiciones con entidad en una sola dimensión.
    pub fn positions_in(&self, dimension: Dimension) -> Vec<BlockCoord> {
        self.map
            .keys()
            .filter(|(stored, _)| *stored == dimension)
            .map(|(_, position)| *position)
            .collect()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// ¿Hay algo nuevo que guardar? Lo deja a falso.
    /// Hay cambios sin guardar, sin consumirlos (el guardado de texto los consume después).
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Un tic de tolva en `position`: empuja un objeto hacia donde mira y tira de uno
    /// del contenedor de encima, siempre en la misma dimensión. `facing` y `enabled`
    /// salen del estado del bloque.
    pub fn tick_hopper(
        &mut self,
        dimension: Dimension,
        position: BlockCoord,
        facing: &str,
        enabled: bool,
    ) -> bool {
        let key = (dimension, position);
        let Some(hopper) = self.map.get_mut(&key) else {
            return false;
        };
        hopper.hopper_cooldown -= 1;
        if hopper.hopper_cooldown > 0 || !enabled {
            return false;
        }
        hopper.hopper_cooldown = 0;
        let mut moved = false;
        // Empujar.
        let target_pos = position.offset(facing_offset(facing));
        let target = (dimension, target_pos);
        if target_pos != position && self.map.contains_key(&target) {
            let from_above = facing == "down";
            let items = self.map[&key].items.clone();
            for (slot, stack) in items.iter().enumerate() {
                if stack.is_empty() {
                    continue;
                }
                let inserted = self
                    .map
                    .get_mut(&target)
                    .is_some_and(|entity| insert_one(entity, *stack, from_above));
                if inserted {
                    if let Some(hopper) = self.map.get_mut(&key) {
                        hopper.items[slot] = stack.shrink(1);
                    }
                    moved = true;
                    break;
                }
            }
        }
        // Tirar del de encima.
        let above = (dimension, position.offset((0, 1, 0)));
        if let Some(source) = self.map.get(&above) {
            let slots = extract_slots(source);
            let source_items = source.items.clone();
            for slot in slots {
                let stack = source_items[slot];
                if stack.is_empty() {
                    continue;
                }
                let inserted = self
                    .map
                    .get_mut(&key)
                    .is_some_and(|hopper| insert_one(hopper, stack, true));
                if inserted {
                    if let Some(source) = self.map.get_mut(&above) {
                        source.items[slot] = stack.shrink(1);
                    }
                    moved = true;
                    break;
                }
            }
        }
        if moved {
            if let Some(hopper) = self.map.get_mut(&key) {
                hopper.hopper_cooldown = HOPPER_COOLDOWN;
            }
            self.dirty = true;
        }
        moved
    }

    /// Mete una pila en la tolva de `position` (objetos del suelo que caen encima).
    /// Devuelve lo que no cupo.
    pub fn hopper_absorb(
        &mut self,
        dimension: Dimension,
        position: BlockCoord,
        stack: ItemStack,
    ) -> ItemStack {
        let Some(hopper) = self.map.get_mut(&(dimension, position)) else {
            return stack;
        };
        let mut left = stack;
        while !left.is_empty() && insert_one(hopper, left, true) {
            left = left.shrink(1);
        }
        if left != stack {
            self.dirty = true;
        }
        left
    }

    pub fn render(&self) -> String {
        let mut keys: Vec<&(Dimension, BlockCoord)> = self.map.keys().collect();
        keys.sort_by_key(|(dimension, position)| {
            (dimension.index(), position.x, position.y, position.z)
        });
        let mut text = format!("{FORMAT_HEADER}\n");
        for (dimension, position) in keys {
            let entity = &self.map[&(*dimension, *position)];
            let mut fields = vec![format!(
                "items={}",
                text_format::encode_items(&entity.items)
            )];
            if let ContainerBlock::Furnace(_) = entity.kind {
                let state = entity.furnace;
                fields.push(format!(
                    "furnace={}/{}/{}/{}/{}",
                    state.lit_time,
                    state.lit_duration,
                    state.cooking_progress,
                    state.cooking_total,
                    state.stored_xp
                ));
            }
            if entity.kind == ContainerBlock::Brewing {
                let state = entity.brewing;
                fields.push(format!(
                    "brewing={}/{}/{}",
                    state.brew_time, state.fuel, state.ingredient
                ));
            }
            if let Some((table, seed)) = &entity.loot_table {
                fields.push(format!("loot={table}/{seed}"));
            }
            if let Some(token) = dimension_token(*dimension) {
                fields.push(format!("dim={token}"));
            }
            text.push_str(&format!(
                "{} {} {} {} {}\n",
                position.x,
                position.y,
                position.z,
                entity.kind.tag(),
                fields.join(";")
            ));
        }
        text
    }

    /// Lee `block-entities.txt`. Las líneas que no se entienden se saltan.
    pub fn parse(text: &str) -> Self {
        let mut entities = Self::default();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let (Some(x), Some(y), Some(z), Some(kind)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let (Ok(x), Ok(y), Ok(z)) = (x.parse(), y.parse(), z.parse()) else {
                continue;
            };
            let Some(kind) = ContainerBlock::from_tag(kind) else {
                continue;
            };
            let mut entity = BlockEntity::new(kind);
            let mut dimension = Dimension::Overworld;
            for field in parts.next().unwrap_or("").split(';') {
                let (key, value) = field.split_once('=').unwrap_or((field, ""));
                match key {
                    "items" => {
                        for (slot, stack) in
                            text_format::decode_items(value).into_iter().enumerate()
                        {
                            if slot < entity.items.len() {
                                entity.items[slot] = stack;
                            }
                        }
                    }
                    "furnace" => {
                        let numbers: Vec<&str> = value.split('/').collect();
                        let int = |index: usize| {
                            numbers.get(index).and_then(|n| n.parse().ok()).unwrap_or(0)
                        };
                        entity.furnace = FurnaceState {
                            lit_time: int(0),
                            lit_duration: int(1),
                            cooking_progress: int(2),
                            cooking_total: int(3),
                            stored_xp: numbers.get(4).and_then(|n| n.parse().ok()).unwrap_or(0.0),
                        };
                    }
                    "brewing" => {
                        let numbers: Vec<i32> =
                            value.split('/').filter_map(|n| n.parse().ok()).collect();
                        if numbers.len() == 3 {
                            entity.brewing = BrewingState {
                                brew_time: numbers[0],
                                fuel: numbers[1],
                                ingredient: numbers[2],
                            };
                        }
                    }
                    "loot" => {
                        if let Some((table, seed)) = value.rsplit_once('/') {
                            entity.loot_table = Some((table.to_owned(), seed.parse().unwrap_or(0)));
                        }
                    }
                    // Un `dim` que no se reconoce se queda en el overworld, igual que si falta.
                    "dim" => dimension = Dimension::from_key(value).unwrap_or(Dimension::Overworld),
                    _ => {}
                }
            }
            entities
                .map
                .insert((dimension, BlockCoord::new(x, y, z)), entity);
        }
        entities
    }
}

/// Nombre corto de la dimensión para `block-entities.txt`. El overworld no se escribe.
fn dimension_token(dimension: Dimension) -> Option<&'static str> {
    match dimension {
        Dimension::Overworld => None,
        Dimension::Nether => Some("the_nether"),
        Dimension::End => Some("the_end"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::components::ComponentsRef;
    use crate::domain::crafting::{Ingredient, Recipe, RecipeEntry, Template};
    use mc_registry::domain::item_registry::item_id;

    fn id(name: &str) -> i32 {
        item_id(name).unwrap()
    }

    fn smelting() -> Recipes {
        Recipes::new(vec![RecipeEntry {
            id: "minecraft:iron_ingot".into(),
            group: String::new(),
            category: "misc".into(),
            show_notification: true,
            recipe: Recipe::Cooking {
                kind: CookingKind::Smelting,
                ingredient: Ingredient::new(vec![id("raw_iron")]),
                result: Template {
                    item_id: id("iron_ingot"),
                    count: 1,
                    components: ComponentsRef::EMPTY,
                },
                experience: 0.7,
                time: 200,
            },
        }])
    }

    #[test]
    fn a_furnace_smelts_with_coal_like_vanilla() {
        let recipes = smelting();
        let mut furnace = BlockEntity::new(ContainerBlock::Furnace(CookingKind::Smelting));
        furnace.items[0] = ItemStack::new(id("raw_iron"), 9);
        furnace.items[1] = ItemStack::one(id("coal"));
        let first = tick_furnace(&mut furnace, CookingKind::Smelting, &recipes);
        assert_eq!(first.lit_changed, Some(true));
        assert!(furnace.items[1].is_empty());
        assert_eq!(furnace.furnace.lit_duration, 1600);
        for _ in 0..199 {
            tick_furnace(&mut furnace, CookingKind::Smelting, &recipes);
        }
        assert_eq!(furnace.items[2], ItemStack::one(id("iron_ingot")));
        assert_eq!(furnace.items[0].count, 8);
        // Un carbón cuece 8 objetos (1600 tics).
        for _ in 0..1400 {
            tick_furnace(&mut furnace, CookingKind::Smelting, &recipes);
        }
        assert_eq!(furnace.items[2].count, 8);
        let last = tick_furnace(&mut furnace, CookingKind::Smelting, &recipes);
        assert_eq!(last.lit_changed, Some(false));
        assert!((furnace.furnace.stored_xp - 5.6).abs() < 1e-3);
    }

    #[test]
    fn a_lava_bucket_leaves_the_bucket_and_blast_furnaces_burn_twice_as_fast() {
        let lava = ItemStack::one(id("lava_bucket"));
        assert_eq!(burn_duration(CookingKind::Blasting, lava), 10000);
        let recipes = smelting();
        let mut furnace = BlockEntity::new(ContainerBlock::Furnace(CookingKind::Smelting));
        furnace.items[0] = ItemStack::one(id("raw_iron"));
        furnace.items[1] = lava;
        tick_furnace(&mut furnace, CookingKind::Smelting, &recipes);
        assert_eq!(furnace.items[1], ItemStack::one(id("bucket")));
    }

    #[test]
    fn hoppers_move_one_item_every_eight_ticks() {
        let mut entities = BlockEntities::default();
        let chest_above = BlockCoord::new(0, 65, 0);
        let hopper = BlockCoord::new(0, 64, 0);
        let chest_below = BlockCoord::new(0, 63, 0);
        entities
            .get_or_create(Dimension::Overworld, chest_above, ContainerBlock::Chest)
            .items[0] = ItemStack::new(1, 3);
        entities.get_or_create(Dimension::Overworld, hopper, ContainerBlock::Hopper);
        entities.get_or_create(Dimension::Overworld, chest_below, ContainerBlock::Chest);
        assert!(entities.tick_hopper(Dimension::Overworld, hopper, "down", true));
        assert_eq!(
            entities.get(Dimension::Overworld, hopper).unwrap().items[0],
            ItemStack::one(1)
        );
        for _ in 0..7 {
            assert!(!entities.tick_hopper(Dimension::Overworld, hopper, "down", true));
        }
        assert!(entities.tick_hopper(Dimension::Overworld, hopper, "down", true));
        assert_eq!(
            entities
                .get(Dimension::Overworld, chest_below)
                .unwrap()
                .items[0],
            ItemStack::one(1)
        );
        assert_eq!(
            entities
                .get(Dimension::Overworld, chest_above)
                .unwrap()
                .items[0],
            ItemStack::one(1)
        );
        // Apagada por redstone no hace nada.
        for _ in 0..20 {
            assert!(!entities.tick_hopper(Dimension::Overworld, hopper, "down", false));
        }
    }

    #[test]
    fn the_same_coordinates_in_two_dimensions_do_not_share_a_chest() {
        let mut entities = BlockEntities::default();
        let at = BlockCoord::new(4, 64, 4);
        entities
            .get_or_create(Dimension::Nether, at, ContainerBlock::Chest)
            .items[0] = ItemStack::new(3, 5);
        // Una tolva del overworld no tira del cofre del Nether que hay en la misma columna.
        let hopper = BlockCoord::new(4, 63, 4);
        entities.get_or_create(Dimension::Overworld, hopper, ContainerBlock::Hopper);
        assert!(!entities.tick_hopper(Dimension::Overworld, hopper, "up", true));
        assert_eq!(
            entities.get(Dimension::Nether, at).unwrap().items[0].count,
            5
        );
        entities
            .get_or_create(Dimension::Overworld, at, ContainerBlock::Chest)
            .items[0] = ItemStack::new(1, 2);
        entities
            .get_or_create(Dimension::End, at, ContainerBlock::Chest)
            .items[1] = ItemStack::new(7, 1);

        let text = entities.render();
        let overworld = text
            .lines()
            .find(|line| line.starts_with("4 64 4 chest") && !line.contains("dim="));
        assert!(overworld.is_some(), "{text}");
        assert!(text.contains("dim=the_nether"));
        assert!(text.contains("dim=the_end"));
        let back = BlockEntities::parse(&text);
        assert_eq!(
            back.get(Dimension::Overworld, at).unwrap().items[0].count,
            2
        );
        assert_eq!(back.get(Dimension::Nether, at).unwrap().items[0].count, 5);
        assert_eq!(back.get(Dimension::End, at).unwrap().items[1].count, 1);
        assert!(back.get(Dimension::Nether, hopper).is_none());

        // Una línea antigua, sin `dim`, sigue siendo del overworld.
        let old = BlockEntities::parse("#be1\n8 70 8 chest items=\n");
        assert!(old
            .get(Dimension::Overworld, BlockCoord::new(8, 70, 8))
            .is_some());
        assert!(old
            .get(Dimension::Nether, BlockCoord::new(8, 70, 8))
            .is_none());
        assert!(old.get(Dimension::End, BlockCoord::new(8, 70, 8)).is_none());
    }

    #[test]
    fn the_file_format_round_trips() {
        let mut entities = BlockEntities::default();
        let named = ItemStack::one(id("diamond_sword")).with_damage(3);
        entities
            .get_or_create(
                Dimension::Overworld,
                BlockCoord::new(1, 2, 3),
                ContainerBlock::Chest,
            )
            .items[4] = named;
        let furnace = entities.get_or_create(
            Dimension::Overworld,
            BlockCoord::new(-5, 70, 9),
            ContainerBlock::Furnace(CookingKind::Blasting),
        );
        furnace.furnace.lit_time = 40;
        furnace.furnace.stored_xp = 1.5;
        furnace.items[2] = ItemStack::new(id("iron_ingot"), 3);
        entities
            .get_or_create(
                Dimension::Overworld,
                BlockCoord::new(0, 0, 0),
                ContainerBlock::Barrel,
            )
            .loot_table = Some(("minecraft:chests/simple_dungeon".into(), 42));
        let text = entities.render();
        assert!(!text.contains("dim="));
        let back = BlockEntities::parse(&text);
        assert_eq!(back.len(), 3);
        for position in entities.positions_in(Dimension::Overworld) {
            assert_eq!(
                back.get(Dimension::Overworld, position),
                entities.get(Dimension::Overworld, position)
            );
        }
        assert!(BlockEntities::parse("basura\n1 2 3 nada x\n").is_empty());
    }
}
