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
                stations::on_take_result(self, env, inventory, outcome);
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

    /// `moveItemStackTo`: reparte `stack` por `[start, end)`; devuelve si movió algo.
    fn move_to(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        stack: &mut ItemStack,
        start: usize,
        end: usize,
        backwards: bool,
    ) -> bool {
        let mut changed = false;
        let order: Vec<usize> = if backwards {
            (start..end).rev().collect()
        } else {
            (start..end).collect()
        };
        if stack.max_stack_size() > 1 {
            for &slot in &order {
                if stack.is_empty() {
                    break;
                }
                let target = self.get(inventory, slot);
                if target.is_empty() || !target.same_item_components(*stack) {
                    continue;
                }
                let limit = self.slot_limit(slot, target);
                let total = target.count + stack.count;
                if total <= limit {
                    *stack = ItemStack::empty();
                    self.set(inventory, slot, target.with_count(total));
                    changed = true;
                } else if target.count < limit {
                    *stack = stack.shrink(limit - target.count);
                    self.set(inventory, slot, target.with_count(limit));
                    changed = true;
                }
            }
        }
        if !stack.is_empty() {
            for &slot in &order {
                let target = self.get(inventory, slot);
                if target.is_empty() && self.may_place(env, slot, *stack) {
                    let moved = stack.count.min(self.slot_limit(slot, *stack));
                    self.set(inventory, slot, stack.with_count(moved));
                    *stack = stack.shrink(moved);
                    changed = true;
                    break;
                }
            }
        }
        changed
    }

    /// `quickMoveStack` de cada menú. Devuelve la pila de partida, o vacía si no se movió.
    fn quick_move(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot: usize,
        outcome: &mut MenuOutcome,
    ) -> ItemStack {
        let original = self.get(inventory, slot);
        if original.is_empty() {
            return ItemStack::empty();
        }
        let mut stack = original;
        let (player_start, player_end) = self.player_range();
        let hotbar_start = player_end - 9;
        let in_player = slot >= player_start && slot < player_end;
        // En el menú propio, la armadura y la mano secundaria también son "del contenedor".
        let moved = match self.kind {
            MenuKind::Player => self.quick_move_player(env, inventory, slot, &mut stack),
            _ if self.is_result(slot) => {
                self.move_to(env, inventory, &mut stack, player_start, player_end, true)
            }
            _ if !in_player => self.move_to(
                env,
                inventory,
                &mut stack,
                player_start,
                player_end,
                matches!(
                    self.kind,
                    MenuKind::Generic { .. }
                        | MenuKind::Generic3x3
                        | MenuKind::Hopper
                        | MenuKind::ShulkerBox
                ),
            ),
            _ => {
                let targets = self.quick_move_targets(env, stack);
                let mut moved = false;
                for (start, end) in targets {
                    if self.move_to(env, inventory, &mut stack, start, end, false) {
                        moved = true;
                        break;
                    }
                }
                if !moved
                    && !self.kind.is_workstation()
                    && matches!(
                        self.kind,
                        MenuKind::Generic { .. }
                            | MenuKind::Generic3x3
                            | MenuKind::Hopper
                            | MenuKind::ShulkerBox
                    )
                {
                    false
                } else if !moved {
                    // Entre el inventario y la barra rápida.
                    if slot < hotbar_start {
                        self.move_to(env, inventory, &mut stack, hotbar_start, player_end, false)
                    } else {
                        self.move_to(
                            env,
                            inventory,
                            &mut stack,
                            player_start,
                            hotbar_start,
                            false,
                        )
                    }
                } else {
                    true
                }
            }
        };
        if !moved {
            return ItemStack::empty();
        }
        if self.is_result(slot) {
            // El resultado se ha cogido entero: lo que no cupo cae al suelo.
            self.set(inventory, slot, ItemStack::empty());
            let taken = original.shrink(stack.count);
            self.on_take(env, inventory, slot, original, outcome);
            if !stack.is_empty() {
                outcome.dropped.push(stack);
            }
            let _ = taken;
        } else {
            self.set(inventory, slot, stack);
            if stack.count == original.count {
                return ItemStack::empty();
            }
            let taken = original.shrink(stack.count);
            self.on_take(env, inventory, slot, taken, outcome);
        }
        original
    }

    /// Adónde va una pila del inventario con mayús-clic, según el menú.
    fn quick_move_targets(&self, env: &MenuEnv, stack: ItemStack) -> Vec<(usize, usize)> {
        let n = self.container.len();
        match self.kind {
            MenuKind::Generic { .. }
            | MenuKind::Generic3x3
            | MenuKind::Hopper
            | MenuKind::ShulkerBox => {
                vec![(0, n)]
            }
            MenuKind::Crafting => vec![(1, 10)],
            MenuKind::Furnace(kind) => {
                if env
                    .recipes
                    .is_some_and(|recipes| recipes.is_cookable(kind, stack))
                {
                    vec![(0, 1)]
                } else if stack.properties().fuel > 0 {
                    vec![(1, 2)]
                } else {
                    Vec::new()
                }
            }
            MenuKind::Enchantment => {
                if item_name(stack.item_id) == Some("lapis_lazuli") {
                    vec![(1, 2)]
                } else {
                    vec![(0, 1)]
                }
            }
            MenuKind::Brewing => (0..5)
                .filter(|slot| self.may_place(env, *slot, stack))
                .map(|slot| (slot, slot + 1))
                .collect(),
            _ => (0..n)
                .filter(|slot| !self.is_result(*slot) && self.may_place(env, *slot, stack))
                .map(|slot| (slot, slot + 1))
                .collect(),
        }
    }

    /// `InventoryMenu.quickMoveStack`.
    fn quick_move_player(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot: usize,
        stack: &mut ItemStack,
    ) -> bool {
        let armor_slot = match stack.properties().slot {
            Some(EquipSlot::Head) => Some(5),
            Some(EquipSlot::Chest) => Some(6),
            Some(EquipSlot::Legs) => Some(7),
            Some(EquipSlot::Feet) => Some(8),
            _ => None,
        };
        let offhand_item = stack.properties().slot == Some(EquipSlot::Offhand);
        match slot {
            0 => self.move_to(env, inventory, stack, 9, 45, true),
            1..=8 => self.move_to(env, inventory, stack, 9, 45, false),
            _ if armor_slot.is_some_and(|pos| self.get(inventory, pos).is_empty()) => {
                let pos = armor_slot.unwrap_or(5);
                self.move_to(env, inventory, stack, pos, pos + 1, false)
            }
            _ if offhand_item && self.get(inventory, OFFHAND_MENU_SLOT).is_empty() => {
                self.move_to(env, inventory, stack, 45, 46, false)
            }
            9..=35 => self.move_to(env, inventory, stack, 36, 45, false),
            36..=44 => self.move_to(env, inventory, stack, 9, 36, false),
            _ => self.move_to(env, inventory, stack, 9, 45, false),
        }
    }

    fn reset_quickcraft(&mut self) {
        self.quickcraft_status = 0;
        self.quickcraft_slots.clear();
    }

    /// Aplica un clic. `slot == -999` es fuera de la ventana.
    pub fn click(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot: i16,
        button: i8,
        input: ContainerInput,
    ) -> MenuOutcome {
        let mut outcome = MenuOutcome::default();
        let len = self.len() as i32;
        let slot_index = i32::from(slot);
        if slot_index != -999 && !(-1..len).contains(&slot_index) {
            return outcome;
        }
        let button = i32::from(button);
        self.do_click(env, inventory, slot_index, button, input, &mut outcome);
        self.refresh(env, inventory);
        outcome
    }

    fn do_click(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot_index: i32,
        button: i32,
        input: ContainerInput,
        outcome: &mut MenuOutcome,
    ) {
        if input == ContainerInput::QuickCraft {
            self.quick_craft(env, inventory, slot_index, button, outcome);
            return;
        }
        if self.quickcraft_status != 0 {
            self.reset_quickcraft();
            return;
        }
        let carried = inventory.carried();
        match input {
            ContainerInput::Pickup | ContainerInput::QuickMove if button == 0 || button == 1 => {
                let primary = button == 0;
                if slot_index == -999 {
                    if !carried.is_empty() {
                        if primary {
                            outcome.dropped.push(carried);
                            inventory.set_carried(ItemStack::empty());
                        } else {
                            outcome.dropped.push(carried.with_count(1));
                            inventory.set_carried(carried.shrink(1));
                        }
                    }
                    return;
                }
                if slot_index < 0 {
                    return;
                }
                let slot = slot_index as usize;
                if input == ContainerInput::QuickMove {
                    if !self.may_pickup(env, inventory, slot) {
                        return;
                    }
                    let mut moved = self.quick_move(env, inventory, slot, outcome);
                    // El resultado de fabricar se recalcula entre una vuelta y otra.
                    self.refresh(env, inventory);
                    let mut guard = 0;
                    while !moved.is_empty()
                        && self.get(inventory, slot).item_id == moved.item_id
                        && !self.get(inventory, slot).is_empty()
                        && guard < 128
                    {
                        moved = self.quick_move(env, inventory, slot, outcome);
                        self.refresh(env, inventory);
                        guard += 1;
                    }
                    return;
                }
                let clicked = self.get(inventory, slot);
                if clicked.is_empty() {
                    if !carried.is_empty() {
                        let amount = if primary { carried.count } else { 1 };
                        let left = self.safe_insert(env, inventory, slot, carried, amount);
                        inventory.set_carried(left);
                    }
                } else if self.may_pickup(env, inventory, slot) {
                    if carried.is_empty() {
                        let amount = if primary {
                            clicked.count
                        } else {
                            (clicked.count + 1) / 2
                        };
                        if let Some(taken) = self.try_remove(env, inventory, slot, amount, i32::MAX)
                        {
                            inventory.set_carried(taken);
                            self.on_take(env, inventory, slot, taken, outcome);
                        }
                    } else if self.may_place(env, slot, carried) {
                        if clicked.same_item_components(carried) {
                            let amount = if primary { carried.count } else { 1 };
                            let left = self.safe_insert(env, inventory, slot, carried, amount);
                            inventory.set_carried(left);
                        } else if carried.count <= self.slot_limit(slot, carried) {
                            inventory.set_carried(clicked);
                            self.set(inventory, slot, carried);
                        }
                    } else if clicked.same_item_components(carried) {
                        let room = carried.max_stack_size() - carried.count;
                        if let Some(taken) =
                            self.try_remove(env, inventory, slot, clicked.count, room)
                        {
                            inventory.set_carried(carried.with_count(carried.count + taken.count));
                            self.on_take(env, inventory, slot, taken, outcome);
                        }
                    }
                }
            }
            ContainerInput::Swap if (0..9).contains(&button) || button == 40 => {
                if slot_index < 0 {
                    return;
                }
                let slot = slot_index as usize;
                let source_slot = if button == 40 {
                    OFFHAND_MENU_SLOT
                } else {
                    HOTBAR_MENU_START + button as usize
                };
                let source = inventory.slot(source_slot);
                let target = self.get(inventory, slot);
                if source.is_empty() && target.is_empty() {
                    return;
                }
                if self.player_slot(slot) == Some(source_slot) {
                    return;
                }
                if source.is_empty() {
                    if self.may_pickup(env, inventory, slot) {
                        inventory.set_slot(source_slot, target);
                        self.set(inventory, slot, ItemStack::empty());
                        self.on_take(env, inventory, slot, target, outcome);
                    }
                } else if target.is_empty() {
                    if self.may_place(env, slot, source) {
                        let limit = self.slot_limit(slot, source);
                        if source.count > limit {
                            self.set(inventory, slot, source.with_count(limit));
                            inventory.set_slot(source_slot, source.shrink(limit));
                        } else {
                            inventory.set_slot(source_slot, ItemStack::empty());
                            self.set(inventory, slot, source);
                        }
                    }
                } else if self.may_pickup(env, inventory, slot) && self.may_place(env, slot, source)
                {
                    let limit = self.slot_limit(slot, source);
                    if source.count > limit {
                        self.set(inventory, slot, source.with_count(limit));
                        inventory.set_slot(source_slot, source.shrink(limit));
                        self.on_take(env, inventory, slot, target, outcome);
                        if !inventory.give(target).stored {
                            outcome.dropped.push(target);
                        }
                    } else {
                        inventory.set_slot(source_slot, target);
                        self.set(inventory, slot, source);
                        self.on_take(env, inventory, slot, target, outcome);
                    }
                }
            }
            ContainerInput::Clone => {
                if env.creative && carried.is_empty() && slot_index >= 0 {
                    let stack = self.get(inventory, slot_index as usize);
                    if !stack.is_empty() {
                        inventory.set_carried(stack.with_count(stack.max_stack_size()));
                    }
                }
            }
            ContainerInput::Throw => {
                if !carried.is_empty() || slot_index < 0 {
                    return;
                }
                let slot = slot_index as usize;
                let amount = if button == 0 {
                    1
                } else {
                    self.get(inventory, slot).count
                };
                let mut guard = 0;
                while let Some(taken) = self.try_remove(env, inventory, slot, amount, i32::MAX) {
                    self.on_take(env, inventory, slot, taken, outcome);
                    outcome.dropped.push(taken);
                    guard += 1;
                    if button == 0 || guard > 64 {
                        break;
                    }
                    self.refresh(env, inventory);
                    if self.get(inventory, slot).item_id != taken.item_id {
                        break;
                    }
                }
            }
            ContainerInput::PickupAll => {
                if slot_index < 0 || carried.is_empty() {
                    return;
                }
                let slot = slot_index as usize;
                let clicked = self.get(inventory, slot);
                if !clicked.is_empty() && self.may_pickup(env, inventory, slot) {
                    return;
                }
                let len = self.len();
                let order: Vec<usize> = if button == 0 {
                    (0..len).collect()
                } else {
                    (0..len).rev().collect()
                };
                let mut carried = carried;
                for pass in 0..2 {
                    for &index in &order {
                        if carried.count >= carried.max_stack_size() {
                            break;
                        }
                        let target = self.get(inventory, index);
                        if target.is_empty()
                            || !target.same_item_components(carried)
                            || self.is_result(index)
                            || !self.may_pickup(env, inventory, index)
                        {
                            continue;
                        }
                        if pass == 0 && target.count == target.max_stack_size() {
                            continue;
                        }
                        let room = carried.max_stack_size() - carried.count;
                        if let Some(taken) =
                            self.try_remove(env, inventory, index, target.count, room)
                        {
                            self.on_take(env, inventory, index, taken, outcome);
                            carried = carried.with_count(carried.count + taken.count);
                        }
                    }
                }
                inventory.set_carried(carried);
            }
            _ => {}
        }
    }

    /// Arrastrar con el botón pulsado (`QUICK_CRAFT`): empieza, añade casillas y reparte.
    fn quick_craft(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot_index: i32,
        button: i32,
        outcome: &mut MenuOutcome,
    ) {
        let expected = self.quickcraft_status;
        self.quickcraft_status = button & 3;
        let carried = inventory.carried();
        if ((expected != 1 || self.quickcraft_status != 2) && expected != self.quickcraft_status)
            || carried.is_empty()
        {
            self.reset_quickcraft();
        } else if self.quickcraft_status == 0 {
            self.quickcraft_type = (button >> 2) & 3;
            let valid = self.quickcraft_type == 0
                || self.quickcraft_type == 1
                || (self.quickcraft_type == 2 && env.creative);
            if valid {
                self.quickcraft_status = 1;
                self.quickcraft_slots.clear();
            } else {
                self.reset_quickcraft();
            }
        } else if self.quickcraft_status == 1 {
            if slot_index < 0 {
                return;
            }
            let slot = slot_index as usize;
            if self.can_quick_replace(inventory, slot, carried)
                && self.may_place(env, slot, carried)
                && (self.quickcraft_type == 2
                    || carried.count as usize > self.quickcraft_slots.len())
                && !self.is_result(slot)
                && !self.quickcraft_slots.contains(&slot)
            {
                self.quickcraft_slots.push(slot);
            }
        } else if self.quickcraft_status == 2 {
            if !self.quickcraft_slots.is_empty() {
                if self.quickcraft_slots.len() == 1 {
                    let slot = self.quickcraft_slots[0] as i32;
                    let kind = self.quickcraft_type;
                    self.reset_quickcraft();
                    self.do_click(env, inventory, slot, kind, ContainerInput::Pickup, outcome);
                    return;
                }
                let source = carried;
                let mut remaining = carried.count;
                let slots = self.quickcraft_slots.clone();
                for slot in slots {
                    if self.can_quick_replace(inventory, slot, source)
                        && self.may_place(env, slot, source)
                        && (self.quickcraft_type == 2
                            || source.count as usize >= self.quickcraft_slots.len())
                    {
                        let current = self.get(inventory, slot);
                        let carry = if current.is_empty() { 0 } else { current.count };
                        let max = source.max_stack_size().min(self.slot_limit(slot, source));
                        let place = match self.quickcraft_type {
                            0 => source.count / self.quickcraft_slots.len() as i32,
                            1 => 1,
                            2 => source.max_stack_size(),
                            _ => source.count,
                        };
                        let new_count = (place + carry).min(max);
                        remaining -= new_count - carry;
                        self.set(inventory, slot, source.with_count(new_count));
                    }
                }
                inventory.set_carried(source.with_count(remaining));
            }
            self.reset_quickcraft();
        } else {
            self.reset_quickcraft();
        }
    }

    /// `canItemQuickReplace` con `ignoreSize`.
    fn can_quick_replace(&self, inventory: &Inventory, slot: usize, stack: ItemStack) -> bool {
        let current = self.get(inventory, slot);
        if current.is_empty() {
            return true;
        }
        current.same_item_components(stack) && current.count <= stack.max_stack_size()
    }

    /// Lo que hay que devolver al jugador al cerrar: la rejilla y las casillas de
    /// las mesas de trabajo (el resultado no, se pierde como en vanilla).
    pub fn take_leftovers(&mut self, inventory: &mut Inventory) -> Vec<ItemStack> {
        let mut leftovers = Vec::new();
        match self.kind {
            MenuKind::Player => {
                for slot in 1..5 {
                    let stack = inventory.slot(slot);
                    if !stack.is_empty() {
                        leftovers.push(stack);
                        inventory.set_slot(slot, ItemStack::empty());
                    }
                }
                inventory.set_slot(0, ItemStack::empty());
            }
            kind if kind.is_workstation() => {
                let result = kind.result_slot();
                for (slot, stack) in self.container.iter_mut().enumerate() {
                    if Some(slot) != result && !stack.is_empty() {
                        leftovers.push(*stack);
                    }
                    *stack = ItemStack::empty();
                }
            }
            _ => {}
        }
        leftovers
    }

    /// Cocina de un horno (para quien necesite saber el tipo).
    pub fn cooking_kind(&self) -> Option<CookingKind> {
        match self.kind {
            MenuKind::Furnace(kind) => Some(kind),
            _ => None,
        }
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

    fn empty_inventory() -> Inventory {
        let mut inventory = Inventory::starting();
        for slot in 0..46 {
            inventory.set_slot(slot, ItemStack::empty());
        }
        inventory
    }

    fn planks_recipes() -> Recipes {
        Recipes::new(vec![RecipeEntry {
            id: "minecraft:oak_planks".into(),
            group: "planks".into(),
            category: "building".into(),
            show_notification: true,
            recipe: Recipe::Shapeless {
                ingredients: vec![Ingredient::new(vec![id("oak_log")])],
                result: Template {
                    item_id: id("oak_planks"),
                    count: 4,
                    components: ComponentsRef::EMPTY,
                },
            },
        }])
    }

    #[test]
    fn the_2x2_grid_crafts_and_consumes() {
        let recipes = planks_recipes();
        let env = MenuEnv {
            recipes: Some(&recipes),
            ..MenuEnv::EMPTY
        };
        let mut inventory = empty_inventory();
        let mut menu = Menu::player();
        inventory.set_carried(ItemStack::new(id("oak_log"), 3));
        menu.click(&env, &mut inventory, 1, 0, ContainerInput::Pickup);
        assert_eq!(inventory.slot(0), ItemStack::new(id("oak_planks"), 4));
        // Coger el resultado gasta un tronco.
        menu.click(&env, &mut inventory, 0, 0, ContainerInput::Pickup);
        assert_eq!(inventory.carried(), ItemStack::new(id("oak_planks"), 4));
        assert_eq!(inventory.slot(1), ItemStack::new(id("oak_log"), 2));
        // Mayús-clic fabrica todo lo que queda.
        inventory.set_carried(ItemStack::empty());
        let outcome = menu.click(&env, &mut inventory, 0, 0, ContainerInput::QuickMove);
        assert!(inventory.slot(1).is_empty());
        assert!(inventory.slot(0).is_empty());
        let crafted: i32 = outcome
            .events
            .iter()
            .map(|event| match event {
                MenuEvent::Crafted { count, .. } => *count,
                _ => 0,
            })
            .sum();
        assert_eq!(crafted, 8);
        assert_eq!(inventory.slot(44), ItemStack::new(id("oak_planks"), 8));
    }

    #[test]
    fn tools_do_not_stack_and_armour_goes_to_its_slot() {
        let env = MenuEnv::EMPTY;
        let mut inventory = empty_inventory();
        let mut menu = Menu::player();
        let pick = ItemStack::one(id("iron_pickaxe"));
        inventory.set_slot(36, pick);
        inventory.set_slot(37, pick);
        inventory.set_carried(pick);
        menu.click(&env, &mut inventory, 36, 0, ContainerInput::Pickup);
        // No se apilan: se intercambian.
        assert_eq!(inventory.slot(36), pick);
        assert_eq!(inventory.carried(), pick);
        inventory.set_carried(ItemStack::empty());
        let helmet = ItemStack::one(id("iron_helmet"));
        inventory.set_slot(20, helmet);
        menu.click(&env, &mut inventory, 20, 0, ContainerInput::QuickMove);
        assert_eq!(inventory.slot(5), helmet);
        // Una piedra no entra en la casilla del casco.
        inventory.set_carried(ItemStack::one(1));
        menu.click(&env, &mut inventory, 6, 0, ContainerInput::Pickup);
        assert!(inventory.slot(6).is_empty());
    }

    #[test]
    fn dragging_spreads_the_cursor_evenly() {
        let env = MenuEnv::EMPTY;
        let mut inventory = empty_inventory();
        let mut menu = Menu::player();
        inventory.set_carried(ItemStack::new(1, 10));
        menu.click(&env, &mut inventory, -999, 0, ContainerInput::QuickCraft); // empieza (izquierdo)
        for slot in [9, 10, 11] {
            menu.click(&env, &mut inventory, slot, 1, ContainerInput::QuickCraft);
        }
        menu.click(&env, &mut inventory, -999, 2, ContainerInput::QuickCraft); // termina
        assert_eq!(inventory.slot(9).count, 3);
        assert_eq!(inventory.slot(10).count, 3);
        assert_eq!(inventory.slot(11).count, 3);
        assert_eq!(inventory.carried().count, 1);
    }

    #[test]
    fn a_chest_menu_moves_between_container_and_player() {
        let env = MenuEnv::EMPTY;
        let mut inventory = empty_inventory();
        let mut menu = Menu::new(MenuKind::Generic { rows: 3 }, 1);
        assert_eq!(menu.len(), 63);
        menu.container[0] = ItemStack::new(1, 40);
        menu.click(&env, &mut inventory, 0, 0, ContainerInput::QuickMove);
        // Al revés: la barra rápida primero, desde el final.
        assert_eq!(inventory.slot(44), ItemStack::new(1, 40));
        assert!(menu.container[0].is_empty());
        // Desde la barra (menú 62 = barra 8) vuelve al cofre.
        menu.click(&env, &mut inventory, 62, 0, ContainerInput::QuickMove);
        assert_eq!(menu.container[0], ItemStack::new(1, 40));
        // Doble clic junta las pilas iguales en el cursor.
        menu.container[5] = ItemStack::new(1, 10);
        inventory.set_carried(ItemStack::new(1, 1));
        menu.click(&env, &mut inventory, 30, 0, ContainerInput::PickupAll);
        assert_eq!(inventory.carried().count, 51);
    }

    #[test]
    fn number_keys_swap_with_the_hotbar_and_offhand() {
        let env = MenuEnv::EMPTY;
        let mut inventory = empty_inventory();
        let mut menu = Menu::new(MenuKind::Generic { rows: 1 }, 2);
        menu.container[3] = ItemStack::new(1, 5);
        menu.click(&env, &mut inventory, 3, 2, ContainerInput::Swap);
        assert_eq!(inventory.slot(38), ItemStack::new(1, 5));
        menu.click(&env, &mut inventory, 3, 2, ContainerInput::Swap);
        menu.click(&env, &mut inventory, 3, 40, ContainerInput::Swap);
        assert_eq!(inventory.slot(45), ItemStack::new(1, 5));
    }
}
