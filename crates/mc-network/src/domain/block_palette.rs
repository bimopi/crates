use super::item_stack::ItemStack;

/// Bloques que el jugador puede colocar.
/// `state` es el estado de bloque por defecto del servidor 26.3.
/// `item_id` es el id de red del objeto, tomado del orden de registro de `Items` (id interno + 1).
pub struct PaletteBlock {
    pub name: &'static str,
    pub state: i32,
    pub item_id: i32,
}

pub const BLOCKS: &[PaletteBlock] = &[
    PaletteBlock {
        name: "stone",
        state: 1,
        item_id: 2,
    },
    PaletteBlock {
        name: "grass_block",
        state: 9,
        item_id: 55,
    },
    PaletteBlock {
        name: "dirt",
        state: 10,
        item_id: 56,
    },
    PaletteBlock {
        name: "cobblestone",
        state: 14,
        item_id: 63,
    },
    PaletteBlock {
        name: "oak_planks",
        state: 15,
        item_id: 64,
    },
    PaletteBlock {
        name: "bedrock",
        state: 88,
        item_id: 88,
    },
    PaletteBlock {
        name: "sand",
        state: 121,
        item_id: 89,
    },
    PaletteBlock {
        name: "white_wool",
        state: 2409,
        item_id: 251,
    },
    PaletteBlock {
        name: "oak_log",
        state: 140,
        item_id: 164,
    },
    PaletteBlock {
        name: "glass",
        state: 661,
        item_id: 232,
    },
    PaletteBlock {
        name: "sandstone",
        state: 677,
        item_id: 235,
    },
    PaletteBlock {
        name: "obsidian",
        state: 4925,
        item_id: 395,
    },
    PaletteBlock {
        name: "gold_block",
        state: 3830,
        item_id: 129,
    },
    PaletteBlock {
        name: "bricks",
        state: 3832,
        item_id: 377,
    },
    PaletteBlock {
        name: "netherrack",
        state: 8667,
        item_id: 434,
    },
    PaletteBlock {
        name: "diamond_block",
        state: 6865,
        item_id: 130,
    },
    PaletteBlock {
        name: "glowstone",
        state: 8686,
        item_id: 442,
    },
    PaletteBlock {
        name: "coal_block",
        state: 14760,
        item_id: 113,
    },
];

pub const PLAYER_MENU_SLOTS: usize = 46;
pub const HOTBAR_SIZE: usize = 9;
pub const HOTBAR_MENU_START: usize = 36;
pub const MAIN_MENU_START: usize = 9;

pub fn by_name(name: &str) -> Option<&'static PaletteBlock> {
    BLOCKS.iter().find(|block| block.name == name)
}

pub fn by_item_id(item_id: i32) -> Option<&'static PaletteBlock> {
    BLOCKS.iter().find(|block| block.item_id == item_id)
}

pub fn state_for(name: &str) -> Option<i32> {
    by_name(name).map(|block| block.state)
}

pub fn names() -> Vec<&'static str> {
    BLOCKS.iter().map(|block| block.name).collect()
}

/// Inventario del jugador al entrar: la barra rápida lleva los 9 primeros bloques
/// y la primera fila del inventario el resto de la paleta.
pub fn starting_slots() -> Vec<ItemStack> {
    let mut slots = vec![ItemStack::empty(); PLAYER_MENU_SLOTS];
    for (index, block) in BLOCKS.iter().enumerate() {
        let slot = if index < HOTBAR_SIZE {
            HOTBAR_MENU_START + index
        } else {
            MAIN_MENU_START + (index - HOTBAR_SIZE)
        };
        if let Some(entry) = slots.get_mut(slot) {
            *entry = ItemStack::of(block.item_id);
        }
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotbar_starts_with_stone_and_keeps_the_rest_of_the_palette() {
        let slots = starting_slots();
        assert_eq!(slots.len(), PLAYER_MENU_SLOTS);
        assert_eq!(slots[HOTBAR_MENU_START], ItemStack::of(2));
        assert_eq!(slots[HOTBAR_MENU_START + 8].item_id, BLOCKS[8].item_id);
        assert_eq!(slots[MAIN_MENU_START].item_id, BLOCKS[9].item_id);
        assert_eq!(slots[MAIN_MENU_START + 8].item_id, BLOCKS[17].item_id);
        assert!(slots[0].is_empty());
        assert!(slots[45].is_empty());
    }
}
