//! El clic de contenedor de vanilla (`AbstractContainerMenu.doClick`) sobre
//! cualquier menú: coger, soltar, partir, mayús-clic, tecla numérica, tirar,
//! clonar en creativo, arrastrar (clic rápido) y doble clic.
//!
//! Las reglas de cada casilla (qué se puede poner, cuánto cabe, si es un
//! resultado) dependen del tipo de menú y están aquí mismo, en `may_place`,
//! `slot_limit`, `quick_move` y `on_take`, como los `Slot` de vanilla.

use mc_registry::domain::item_properties::EquipSlot;
use mc_registry::domain::item_registry::item_name;

use super::stations::{self, StationState};
use super::MenuKind;
use crate::domain::crafting::{self, CookingKind, Recipes};
use crate::domain::enchanting::EnchantmentRegistry;
use crate::domain::inventory::{ContainerInput, Inventory, HOTBAR_MENU_START, OFFHAND_MENU_SLOT};
use crate::domain::item_stack::ItemStack;

/// Lo que el menú necesita del juego: recetas, encantamientos y el jugador.
#[derive(Clone, Copy)]
pub struct MenuEnv<'a> {
    pub recipes: Option<&'a Recipes>,
    pub enchantments: Option<&'a EnchantmentRegistry>,
    pub creative: bool,
    /// Nivel de experiencia del jugador (yunque y mesa de encantamientos).
    pub xp_level: i32,
}

impl MenuEnv<'_> {
    pub const EMPTY: MenuEnv<'static> = MenuEnv {
        recipes: None,
        enchantments: None,
        creative: false,
        xp_level: 0,
    };
}

/// Algo que pasó en el menú y que la sesión tiene que aplicar fuera de él.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuEvent {
    /// Se fabricó `count` de un objeto (estadística, logros, libro de recetas).
    Crafted {
        item_id: i32,
        count: i32,
        recipe: Option<usize>,
    },
    /// Se sacó del horno: la sesión da la experiencia guardada en el horno.
    Smelted { item_id: i32, count: i32 },
    /// Se gastaron niveles de experiencia (yunque, mesa de encantamientos).
    SpendLevels(i32),
    /// Experiencia que suelta la piedra de afilar al quitar encantamientos.
    Experience(i32),
    /// Se encantó un objeto.
    Enchanted { item_id: i32, levels: i32 },
    /// Se usó el yunque: puede dañarse.
    AnvilUsed,
}

/// Lo que devuelve un clic.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MenuOutcome {
    /// Pilas que hay que soltar al suelo delante del jugador.
    pub dropped: Vec<ItemStack>,
    pub events: Vec<MenuEvent>,
}

/// Un menú abierto: el tipo, las casillas del contenedor y el estado del clic rápido.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub kind: MenuKind,
    pub container_id: i32,
    pub container: Vec<ItemStack>,
    pub station: StationState,
    quickcraft_status: i32,
    quickcraft_type: i32,
    quickcraft_slots: Vec<usize>,
}

impl Menu {
    pub fn new(kind: MenuKind, container_id: i32) -> Self {
        Self {
            kind,
            container_id,
            container: vec![ItemStack::empty(); kind.container_size()],
            station: StationState::default(),
            quickcraft_status: 0,
            quickcraft_type: 0,
            quickcraft_slots: Vec::new(),
        }
    }

    /// El menú del inventario propio (id 0).
    pub fn player() -> Self {
        Self::new(MenuKind::Player, 0)
    }

    /// Número de casillas del menú (contenedor + 36 del jugador, o 46 en el propio).
    pub fn len(&self) -> usize {
        match self.kind {
            MenuKind::Player => crate::domain::inventory::MENU_SLOTS,
            _ => self.container.len() + 36,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Casilla del menú → casilla del menú del jugador, si es del jugador.
    pub fn player_slot(&self, slot: usize) -> Option<usize> {
        if self.kind == MenuKind::Player {
            return Some(slot);
        }
        let n = self.container.len();
        match slot.checked_sub(n)? {
            local @ 0..=26 => Some(9 + local),
            local @ 27..=35 => Some(HOTBAR_MENU_START + local - 27),
            _ => None,
        }
    }

    pub fn get(&self, inventory: &Inventory, slot: usize) -> ItemStack {
        match self.player_slot(slot) {
            Some(player) => inventory.slot(player),
            None => self
                .container
                .get(slot)
                .copied()
                .unwrap_or_else(ItemStack::empty),
        }
    }

    pub fn all_slots(&self, inventory: &Inventory) -> Vec<ItemStack> {
        (0..self.len())
            .map(|slot| self.get(inventory, slot))
            .collect()
    }

    fn set(&mut self, inventory: &mut Inventory, slot: usize, stack: ItemStack) {
        match self.player_slot(slot) {
            Some(player) => {
                inventory.set_slot(player, stack);
            }
            None => {
                if let Some(entry) = self.container.get_mut(slot) {
                    *entry = stack;
                }
            }
        }
    }

    /// Rango de casillas del jugador dentro del menú (inventario y barra).
    fn player_range(&self) -> (usize, usize) {
        match self.kind {
            MenuKind::Player => (9, 45),
            _ => (self.container.len(), self.container.len() + 36),
        }
    }

    /// ¿Esta casilla es un resultado calculado?
    fn is_result(&self, slot: usize) -> bool {
        self.kind.result_slot() == Some(slot)
    }

    /// `Slot.mayPlace`.
    pub fn may_place(&self, env: &MenuEnv, slot: usize, stack: ItemStack) -> bool {
        if self.is_result(slot) {
            return false;
        }
        let props = stack.properties();
        let name = item_name(stack.item_id).unwrap_or("");
        match self.kind {
            MenuKind::Player => match slot {
                5 => props.slot == Some(EquipSlot::Head),
                6 => props.slot == Some(EquipSlot::Chest),
                7 => props.slot == Some(EquipSlot::Legs),
                8 => props.slot == Some(EquipSlot::Feet),
                _ => true,
            },
            _ if self.player_slot(slot).is_some() => true,
            MenuKind::ShulkerBox => !name.ends_with("shulker_box"),
            MenuKind::Furnace(kind) => match slot {
                1 => props.fuel > 0 || name == "bucket",
                2 => false,
                _ => {
                    let _ = kind;
                    true
                }
            },
            MenuKind::Enchantment => match slot {
                1 => name == "lapis_lazuli",
                _ => true,
            },
            MenuKind::Grindstone => stations::grindstone_accepts(stack),
            MenuKind::Smithing => env
                .recipes
                .is_some_and(|recipes| recipes.smithing_accepts(slot, stack)),
            MenuKind::Loom => match slot {
                0 => name.ends_with("_banner"),
                1 => name.ends_with("_dye"),
                2 => name.ends_with("banner_pattern"),
                _ => false,
            },
            MenuKind::Cartography => match slot {
                0 => name == "filled_map",
                1 => matches!(name, "paper" | "map" | "glass_pane"),
                _ => false,
            },
            MenuKind::Brewing => super::brewing::accepts(slot, stack),
            _ => true,
        }
    }

    /// Lo que cabe en la casilla de esa pila (`Slot.getMaxStackSize(stack)`).
    pub fn slot_limit(&self, slot: usize, stack: ItemStack) -> i32 {
        let container_max = match self.kind {
            MenuKind::Player if (5..=8).contains(&slot) => 1,
            MenuKind::Enchantment if slot == 0 => 1,
            MenuKind::Brewing if slot <= 2 => 1,
            // `FurnaceFuelSlot.getMaxStackSize`: solo cabe un cubo vacío por casilla.
            MenuKind::Furnace(_) if slot == 1 && item_name(stack.item_id) == Some("bucket") => 1,
            _ => 99,
        };
        container_max.min(stack.max_stack_size())
    }

    /// `Slot.mayPickup`: la maldición de ligamento no deja quitarse la armadura.
    fn may_pickup(&self, env: &MenuEnv, inventory: &Inventory, slot: usize) -> bool {
        if self.kind == MenuKind::Player && (5..=8).contains(&slot) && !env.creative {
            let stack = self.get(inventory, slot);
            if stack.enchantment_level("minecraft:binding_curse") > 0 {
                return false;
            }
        }
        if self.kind == MenuKind::Anvil && slot == 2 {
            return stations::anvil_can_take(&self.station, env);
        }
        true
    }

    /// `Slot.allowModification`.
    fn allow_modification(&self, env: &MenuEnv, inventory: &Inventory, slot: usize) -> bool {
        self.may_pickup(env, inventory, slot)
            && self.may_place(env, slot, self.get(inventory, slot))
    }

    /// `Slot.remove`: un resultado calculado se coge entero.
    fn remove(&mut self, inventory: &mut Inventory, slot: usize, amount: i32) -> ItemStack {
        let current = self.get(inventory, slot);
        if current.is_empty() {
            return ItemStack::empty();
        }
        let taken = if self.is_result(slot) {
            current.count
        } else {
            amount.min(current.count)
        };
        self.set(inventory, slot, current.shrink(taken));
        current.with_count(taken)
    }

    /// `Slot.tryRemove`.
    fn try_remove(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot: usize,
        amount: i32,
        max_amount: i32,
    ) -> Option<ItemStack> {
        if !self.may_pickup(env, inventory, slot) {
            return None;
        }
        let current = self.get(inventory, slot);
        if !self.allow_modification(env, inventory, slot) && max_amount < current.count {
            return None;
        }
        let taken = self.remove(inventory, slot, amount.min(max_amount));
        (!taken.is_empty()).then_some(taken)
    }

    /// `Slot.safeInsert`: mete lo que quepa de `amount` y devuelve lo que sobra.
    fn safe_insert(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot: usize,
        stack: ItemStack,
        amount: i32,
    ) -> ItemStack {
        if stack.is_empty() || !self.may_place(env, slot, stack) {
            return stack;
        }
        let current = self.get(inventory, slot);
        let movable = amount
            .min(stack.count)
            .min(self.slot_limit(slot, stack) - current.count);
        if movable <= 0 {
            return stack;
        }
        if current.is_empty() {
            self.set(inventory, slot, stack.with_count(movable));
        } else if current.same_item_components(stack) {
            self.set(inventory, slot, current.with_count(current.count + movable));
        } else {
            return stack;
        }
        stack.shrink(movable)
    }

    /// `Slot.onTake`: fabricar gasta la rejilla, el horno da experiencia...
    fn on_take(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot: usize,
        taken: ItemStack,
        outcome: &mut MenuOutcome,
    ) {
        if taken.is_empty() {
            return;
        }
        match (self.kind, slot) {
            (MenuKind::Player, 0) | (MenuKind::Crafting, 0) => {
                let recipe = self.station.recipe;
                outcome.events.push(MenuEvent::Crafted {
                    item_id: taken.item_id,
                    count: taken.count,
                    recipe,
                });
                self.consume_crafting_grid(inventory, outcome);
            }
            (MenuKind::Furnace(_), 2) => outcome.events.push(MenuEvent::Smelted {
                item_id: taken.item_id,
                count: taken.count,
            }),
            _ if self.is_result(slot) => {
                stations::on_take_result(self, env, inventory, taken, outcome);
            }
            _ => {}
        }
    }

    /// Casillas de la rejilla de fabricación dentro del menú y su ancho.
    fn crafting_grid(&self) -> Option<(usize, std::ops::Range<usize>)> {
        match self.kind {
            MenuKind::Player => Some((2, 1..5)),
            MenuKind::Crafting => Some((3, 1..10)),
            _ => None,
        }
    }

    /// `ResultSlot.onTake`: gasta uno de cada casilla y deja los restos (el cubo
    /// de la leche...). Si la casilla sigue ocupada, el resto va al inventario.
    fn consume_crafting_grid(&mut self, inventory: &mut Inventory, outcome: &mut MenuOutcome) {
        let Some((_, range)) = self.crafting_grid() else {
            return;
        };
        let grid: Vec<ItemStack> = range
            .clone()
            .map(|slot| self.get(inventory, slot))
            .collect();
        let remainders = crafting::remaining_items(&grid);
        for (offset, slot) in range.enumerate() {
            let current = grid[offset];
            if current.is_empty() {
                continue;
            }
            let left = current.shrink(1);
            let remainder = remainders[offset];
            if remainder.is_empty() {
                self.set(inventory, slot, left);
            } else if left.is_empty() {
                self.set(inventory, slot, remainder);
            } else {
                self.set(inventory, slot, left);
                if !inventory.give(remainder).stored {
                    outcome.dropped.push(remainder);
                }
            }
        }
    }

    /// Recalcula los resultados después de un cambio (`slotsChanged`).
    pub fn refresh(&mut self, env: &MenuEnv, inventory: &mut Inventory) {
        if let Some((width, range)) = self.crafting_grid() {
            let grid: Vec<ItemStack> = range.map(|slot| self.get(inventory, slot)).collect();
            let found = env
                .recipes
                .and_then(|recipes| recipes.find_crafting(width, &grid));
            self.station.recipe = found.as_ref().map(|found| found.index);
            let result = found.map_or(ItemStack::empty(), |found| found.result);
            self.set(inventory, 0, result);
            return;
        }
        stations::refresh(self, env);
    }
}
include!("menu/move_to_to_do_click.rs");
include!("menu/quick_craft_to_number_keys_swap_with.rs");
