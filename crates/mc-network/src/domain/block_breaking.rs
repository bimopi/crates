/// Tipo de herramienta. Acelera y, si el bloque lo exige, permite soltar el objeto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    None,
    Pickaxe,
    Axe,
    Shovel,
    Hoe,
    Sword,
    Shears,
}

/// Dureza y herramienta de un estado de bloque, tomadas de 26.3.
/// `hardness` es `destroyTime`; `-1` es irrompible. `min_tier`: 1 madera/oro,
/// 2 piedra/cobre, 3 hierro, 4 diamante/netherita.
#[derive(Clone, Copy)]
pub struct BlockBreaking {
    pub state: i32,
    pub hardness: f32,
    pub kind: ToolKind,
    pub requires_tool: bool,
    pub min_tier: i32,
}

#[path = "tables/breaking_blocks.rs"]
mod breaking_blocks;

pub use breaking_blocks::BLOCKS;

/// Herramienta por objeto: tipo, nivel y velocidad de minado.
pub struct Tool {
    pub item_id: i32,
    pub kind: ToolKind,
    pub tier: i32,
    pub speed: f32,
}

/// La tabla está ordenada por `item_id` para poder buscarla con bisección.
pub const TOOLS: &[Tool] = &[
    Tool {
        item_id: 1025,
        kind: ToolKind::Sword,
        tier: 1,
        speed: 1.5,
    },
    Tool {
        item_id: 1026,
        kind: ToolKind::Shovel,
        tier: 1,
        speed: 2.0,
    },
    Tool {
        item_id: 1027,
        kind: ToolKind::Pickaxe,
        tier: 1,
        speed: 2.0,
    },
    Tool {
        item_id: 1028,
        kind: ToolKind::Axe,
        tier: 1,
        speed: 2.0,
    },
    Tool {
        item_id: 1029,
        kind: ToolKind::Hoe,
        tier: 1,
        speed: 2.0,
    },
    Tool {
        item_id: 1030,
        kind: ToolKind::Sword,
        tier: 2,
        speed: 1.5,
    },
    Tool {
        item_id: 1031,
        kind: ToolKind::Shovel,
        tier: 2,
        speed: 5.0,
    },
    Tool {
        item_id: 1032,
        kind: ToolKind::Pickaxe,
        tier: 2,
        speed: 5.0,
    },
    Tool {
        item_id: 1033,
        kind: ToolKind::Axe,
        tier: 2,
        speed: 5.0,
    },
    Tool {
        item_id: 1034,
        kind: ToolKind::Hoe,
        tier: 2,
        speed: 5.0,
    },
    Tool {
        item_id: 1035,
        kind: ToolKind::Sword,
        tier: 2,
        speed: 1.5,
    },
    Tool {
        item_id: 1036,
        kind: ToolKind::Shovel,
        tier: 2,
        speed: 4.0,
    },
    Tool {
        item_id: 1037,
        kind: ToolKind::Pickaxe,
        tier: 2,
        speed: 4.0,
    },
    Tool {
        item_id: 1038,
        kind: ToolKind::Axe,
        tier: 2,
        speed: 4.0,
    },
    Tool {
        item_id: 1039,
        kind: ToolKind::Hoe,
        tier: 2,
        speed: 4.0,
    },
    Tool {
        item_id: 1040,
        kind: ToolKind::Sword,
        tier: 1,
        speed: 1.5,
    },
    Tool {
        item_id: 1041,
        kind: ToolKind::Shovel,
        tier: 1,
        speed: 12.0,
    },
    Tool {
        item_id: 1042,
        kind: ToolKind::Pickaxe,
        tier: 1,
        speed: 12.0,
    },
    Tool {
        item_id: 1043,
        kind: ToolKind::Axe,
        tier: 1,
        speed: 12.0,
    },
    Tool {
        item_id: 1044,
        kind: ToolKind::Hoe,
        tier: 1,
        speed: 12.0,
    },
    Tool {
        item_id: 1045,
        kind: ToolKind::Sword,
        tier: 3,
        speed: 1.5,
    },
    Tool {
        item_id: 1046,
        kind: ToolKind::Shovel,
        tier: 3,
        speed: 6.0,
    },
    Tool {
        item_id: 1047,
        kind: ToolKind::Pickaxe,
        tier: 3,
        speed: 6.0,
    },
    Tool {
        item_id: 1048,
        kind: ToolKind::Axe,
        tier: 3,
        speed: 6.0,
    },
    Tool {
        item_id: 1049,
        kind: ToolKind::Hoe,
        tier: 3,
        speed: 6.0,
    },
    Tool {
        item_id: 1050,
        kind: ToolKind::Sword,
        tier: 4,
        speed: 1.5,
    },
    Tool {
        item_id: 1051,
        kind: ToolKind::Shovel,
        tier: 4,
        speed: 8.0,
    },
    Tool {
        item_id: 1052,
        kind: ToolKind::Pickaxe,
        tier: 4,
        speed: 8.0,
    },
    Tool {
        item_id: 1053,
        kind: ToolKind::Axe,
        tier: 4,
        speed: 8.0,
    },
    Tool {
        item_id: 1054,
        kind: ToolKind::Hoe,
        tier: 4,
        speed: 8.0,
    },
    Tool {
        item_id: 1055,
        kind: ToolKind::Sword,
        tier: 4,
        speed: 1.5,
    },
    Tool {
        item_id: 1056,
        kind: ToolKind::Shovel,
        tier: 4,
        speed: 9.0,
    },
    Tool {
        item_id: 1057,
        kind: ToolKind::Pickaxe,
        tier: 4,
        speed: 9.0,
    },
    Tool {
        item_id: 1058,
        kind: ToolKind::Axe,
        tier: 4,
        speed: 9.0,
    },
    Tool {
        item_id: 1059,
        kind: ToolKind::Hoe,
        tier: 4,
        speed: 9.0,
    },
    Tool {
        item_id: 1255,
        kind: ToolKind::Shears,
        tier: 4,
        speed: 5.0,
    },
];

/// Dureza y herramienta de un estado de bloque, si está en la tabla.
/// La tabla guarda un estado por bloque (el de defecto). El pasto nevado, un
/// tronco girado o una hojarasca con otro segmento usan ese mismo registro.
pub fn block_breaking(state: i32) -> Option<&'static BlockBreaking> {
    let door = super::neighbor_updates::door_default_state(state);
    let block = super::block_state::block(state);
    for candidate in [
        door,
        block.map(|entry| entry.default),
        block.map(|entry| entry.first),
        Some(state),
    ]
    .into_iter()
    .flatten()
    {
        if let Ok(index) = BLOCKS.binary_search_by_key(&candidate, |entry| entry.state) {
            return Some(&BLOCKS[index]);
        }
    }
    None
}

/// Herramienta que representa un objeto, si la hay.
pub fn tool_for_item(item_id: i32) -> Option<&'static Tool> {
    TOOLS
        .binary_search_by_key(&item_id, |entry| entry.item_id)
        .ok()
        .map(|index| &TOOLS[index])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variant_breaks_like_the_default_state() {
        let snowy = block_breaking(8).expect("pasto con nieve");
        assert!((snowy.hardness - block_breaking(9).unwrap().hardness).abs() < f32::EPSILON);
        let upright = block_breaking(141).expect("tronco vertical");
        assert!((upright.hardness - 2.0).abs() < 0.001);
        let litter = block_breaking(33697).expect("hojarasca");
        assert_eq!(litter.hardness, 0.0);
    }
}
