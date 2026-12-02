use super::block_palette;
use super::containers::menu::{Menu, MenuEnv};
use super::item_stack::ItemStack;

/// Número de casillas del menú del jugador (`InventoryMenu`, id de contenedor 0).
pub const MENU_SLOTS: usize = 46;
/// Tamaño de la barra rápida.
pub const HOTBAR_SIZE: usize = 9;
/// Primera casilla del menú ocupada por la barra rápida.
pub const HOTBAR_MENU_START: usize = 36;
/// Primera casilla del menú ocupada por el inventario principal.
pub const MAIN_MENU_START: usize = 9;
/// Primera casilla del menú ocupada por la armadura (cabeza).
pub const ARMOR_MENU_START: usize = 5;
/// Casilla del menú de la mano secundaria.
pub const OFFHAND_MENU_SLOT: usize = 45;
/// Casilla del menú del resultado de fabricación.
pub const CRAFT_RESULT_SLOT: usize = 0;
/// Primera casilla del menú de la rejilla de fabricación 2x2.
pub const CRAFT_GRID_START: usize = 1;
/// Tamaño del `Inventory` de vanilla, usado por `SetPlayerInventory`.
pub const INVENTORY_SIZE: usize = 41;
/// Tamaño máximo de una pila de la mayoría de objetos. Cada objeto tiene el suyo
/// (`ItemStack::max_stack_size`): las herramientas 1, las perlas 16...
pub const MAX_STACK: i32 = 64;

/// Tipo de clic de contenedor tal como llega en el paquete `ContainerClick`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerInput {
    Pickup,
    QuickMove,
    Swap,
    Clone,
    Throw,
    QuickCraft,
    PickupAll,
}

impl ContainerInput {
    /// Traduce el id del protocolo (0..=6) al tipo de clic; los desconocidos son `Pickup`.
    pub fn from_id(id: i32) -> Self {
        match id {
            0 => Self::Pickup,
            1 => Self::QuickMove,
            2 => Self::Swap,
            3 => Self::Clone,
            4 => Self::Throw,
            5 => Self::QuickCraft,
            6 => Self::PickupAll,
            _ => Self::Pickup,
        }
    }
}

/// Resultado de un clic de contenedor: lo que hay que reenviar al cliente.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClickOutcome {
    /// Casillas del menú cuyo contenido cambió y hay que reenviar.
    pub changed: Vec<usize>,
    pub carried_changed: bool,
    /// Cambió la casilla seleccionada de la barra rápida (el cliente necesita `SetHeldSlot`).
    pub held_changed: bool,
    /// Pilas que deben aparecer como objetos en el suelo (`Throw`).
    pub dropped: Vec<ItemStack>,
}

/// Resultado de `give`: lo que se guardó y lo que hay que reenviar.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GiveOutcome {
    /// Verdadero si la pila entera cupo en las 36 casillas del inventario.
    pub stored: bool,
    pub changed: Vec<usize>,
    pub held_changed: bool,
}

/// Inventario del jugador y pila arrastrada por el cursor.
/// `slots` está en orden de menú; la pila arrastrada vive aparte.
#[derive(Debug, Clone)]
pub struct Inventory {
    slots: [ItemStack; MENU_SLOTS],
    selected: usize,
    carried: ItemStack,
}

impl Default for Inventory {
    fn default() -> Self {
        Self::empty()
    }
}

impl Inventory {
    /// Inventario de un jugador nuevo y base para cargar solo sus casillas guardadas.
    pub fn empty() -> Self {
        Self {
            slots: [ItemStack::empty(); MENU_SLOTS],
            selected: 0,
            carried: ItemStack::empty(),
        }
    }

    /// Paleta de desarrollo. Las sesiones no la dan al entrar.
    pub fn starting() -> Self {
        let mut slots = [ItemStack::empty(); MENU_SLOTS];
        for (index, stack) in block_palette::starting_slots().into_iter().enumerate() {
            if let Some(entry) = slots.get_mut(index) {
                *entry = stack;
            }
        }
        Self {
            slots,
            selected: 0,
            carried: ItemStack::empty(),
        }
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Solo acepta 0..HOTBAR_SIZE. Devuelve verdadero si cambió.
    pub fn set_selected(&mut self, slot: usize) -> bool {
        if slot >= HOTBAR_SIZE || slot == self.selected {
            return false;
        }
        self.selected = slot;
        true
    }

    /// Casilla del menú `HOTBAR_MENU_START + selected`.
    pub fn held(&self) -> ItemStack {
        self.slots[HOTBAR_MENU_START + self.selected]
    }

    pub fn carried(&self) -> ItemStack {
        self.carried
    }

    pub fn set_carried(&mut self, stack: ItemStack) {
        self.carried = stack;
    }

    /// Pila vacía si la casilla está fuera de rango.
    pub fn slot(&self, menu_slot: usize) -> ItemStack {
        self.slots
            .get(menu_slot)
            .copied()
            .unwrap_or_else(ItemStack::empty)
    }

    /// Falso si la casilla está fuera de rango.
    pub fn set_slot(&mut self, menu_slot: usize, stack: ItemStack) -> bool {
        match self.slots.get_mut(menu_slot) {
            Some(entry) => {
                *entry = stack;
                true
            }
            None => false,
        }
    }

    /// Las 46 casillas en orden de menú.
    pub fn menu_slots(&self) -> Vec<ItemStack> {
        self.slots.to_vec()
    }

    pub fn offhand(&self) -> ItemStack {
        self.slots[OFFHAND_MENU_SLOT]
    }

    /// `index`: 0 pies, 1 piernas, 2 pecho, 3 cabeza.
    pub fn armor(&self, index: usize) -> ItemStack {
        match index {
            0..=3 => self.slots[8 - index],
            _ => ItemStack::empty(),
        }
    }

    /// Primera casilla de la barra rápida que contiene el objeto, si existe.
    pub fn hotbar_index_of(&self, item_id: i32) -> Option<usize> {
        (0..HOTBAR_SIZE).find(|&index| {
            let stack = self.slots[HOTBAR_MENU_START + index];
            !stack.is_empty() && stack.item_id == item_id
        })
    }

    /// Aplica un clic de contenedor sobre el menú propio (sin recetas) y devuelve
    /// lo que hay que reenviar. La sesión usa `containers::menu::Menu` con las
    /// recetas; esto queda para quien solo necesita el inventario.
    pub fn click(
        &mut self,
        menu_slot: i16,
        button: i8,
        input: ContainerInput,
        creative: bool,
    ) -> ClickOutcome {
        let before = self.slots;
        let held_before = self.held();
        let carried_before = self.carried;
        let env = MenuEnv {
            creative,
            ..MenuEnv::EMPTY
        };
        let mut menu = Menu::player();
        let result = menu.click(&env, self, menu_slot, button, input);
        // Sin recetas, la casilla de resultado no cambia por un clic.
        self.slots[CRAFT_RESULT_SLOT] = before[CRAFT_RESULT_SLOT];
        let mut outcome = ClickOutcome {
            changed: (0..MENU_SLOTS)
                .filter(|slot| self.slots[*slot] != before[*slot])
                .collect(),
            dropped: result.dropped,
            ..ClickOutcome::default()
        };
        outcome.carried_changed = self.carried != carried_before;
        outcome.held_changed = self.held() != held_before;
        outcome
    }

    /// `Inventory.add`: reparte una pila por el inventario. Primero las pilas iguales
    /// con hueco (la mano, la mano secundaria, la barra y el inventario) y luego las
    /// casillas vacías (barra y después inventario).
    pub fn give(&mut self, stack: ItemStack) -> GiveOutcome {
        let mut outcome = GiveOutcome {
            stored: true,
            changed: Vec::new(),
            held_changed: false,
        };
        if stack.is_empty() {
            return outcome;
        }
        let held_before = self.held();
        let mut order: Vec<usize> = vec![HOTBAR_MENU_START + self.selected, OFFHAND_MENU_SLOT];
        order.extend(HOTBAR_MENU_START..HOTBAR_MENU_START + HOTBAR_SIZE);
        order.extend(MAIN_MENU_START..HOTBAR_MENU_START);
        let mut seen = Vec::with_capacity(order.len());
        order.retain(|slot| {
            let fresh = !seen.contains(slot);
            seen.push(*slot);
            fresh
        });
        let empty_order: Vec<usize> = (HOTBAR_MENU_START..HOTBAR_MENU_START + HOTBAR_SIZE)
            .chain(MAIN_MENU_START..HOTBAR_MENU_START)
            .collect();
        let leftover = self.merge_into(stack, &order, &empty_order, &mut outcome.changed);
        outcome.stored = leftover.is_empty();
        outcome.held_changed = self.held() != held_before;
        outcome
    }

    /// Las 46 casillas del menú, para quien las edita en bloque.
    pub fn slots_mut(&mut self) -> &mut [ItemStack; MENU_SLOTS] {
        &mut self.slots
    }

    /// Casilla del menú -> índice del `Inventory` de vanilla, o `None`.
    pub fn menu_to_inventory(menu_slot: usize) -> Option<usize> {
        match menu_slot {
            36..=44 => Some(menu_slot - HOTBAR_MENU_START),
            9..=35 => Some(menu_slot),
            8 => Some(36),
            7 => Some(37),
            6 => Some(38),
            5 => Some(39),
            45 => Some(40),
            _ => None,
        }
    }

    /// Casilla del menú -> ordinal de `EquipmentSlot` para `SetEquipment`:
    /// 5 -> 5 (cabeza), 6 -> 4 (pecho), 7 -> 3 (piernas), 8 -> 2 (pies), 45 -> 1 (mano secundaria).
    pub fn equipment_ordinal(menu_slot: usize) -> Option<u8> {
        match menu_slot {
            5 => Some(5),
            6 => Some(4),
            7 => Some(3),
            8 => Some(2),
            45 => Some(1),
            _ => None,
        }
    }

    /// Reparte `stack`: primero apila en las casillas de `stack_order` con el mismo
    /// objeto y componentes, luego ocupa las vacías de `empty_order`. Respeta la pila
    /// máxima de cada objeto. Devuelve lo que no cupo.
    fn merge_into(
        &mut self,
        stack: ItemStack,
        stack_order: &[usize],
        empty_order: &[usize],
        changed: &mut Vec<usize>,
    ) -> ItemStack {
        let max = stack.max_stack_size();
        let mut remaining = stack.count;
        for &index in stack_order {
            if remaining <= 0 {
                break;
            }
            let target = self.slots[index];
            if target.is_empty() || !target.same_item_components(stack) {
                continue;
            }
            let room = max - target.count;
            if room <= 0 {
                continue;
            }
            let moved = remaining.min(room);
            self.slots[index] = target.with_count(target.count + moved);
            remaining -= moved;
            changed.push(index);
        }
        for &index in empty_order {
            if remaining <= 0 {
                break;
            }
            if !self.slots[index].is_empty() {
                continue;
            }
            let moved = remaining.min(max);
            self.slots[index] = stack.with_count(moved);
            remaining -= moved;
            changed.push(index);
        }
        stack.with_count(remaining)
    }
}
include!("inventory/new_or_restored_inventory_to_armor_selection_and_hotbar.rs");
