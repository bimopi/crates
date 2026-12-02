//! Bloques de 26.3 (protocolo 777): nombre, primer estado, estado por defecto,
//! propiedades, reacción a pistones, inflamabilidad y tags. Generado por
//! `tools/gen_block_table.py` desde `blocks.json`, los tags y `Blocks.java`.
//! No editar a mano.

use super::{BlockDef, Prop};

const P0: Prop = Prop {
    name: "snowy",
    values: &["true", "false"],
};
const P1: Prop = Prop {
    name: "axis",
    values: &["x", "y", "z"],
};
const P2: Prop = Prop {
    name: "stage",
    values: &["0", "1"],
};
const P3: Prop = Prop {
    name: "age",
    values: &["0", "1", "2", "3", "4"],
};
const P4: Prop = Prop {
    name: "hanging",
    values: &["true", "false"],
};
const P5: Prop = Prop {
    name: "waterlogged",
    values: &["true", "false"],
};
const P6: Prop = Prop {
    name: "level",
    values: &[
        "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
    ],
};
const P7: Prop = Prop {
    name: "dusted",
    values: &["0", "1", "2", "3"],
};
const P8: Prop = Prop {
    name: "distance",
    values: &["1", "2", "3", "4", "5", "6", "7"],
};
const P9: Prop = Prop {
    name: "persistent",
    values: &["true", "false"],
};
const P10: Prop = Prop {
    name: "facing",
    values: &["north", "east", "south", "west", "up", "down"],
};
const P11: Prop = Prop {
    name: "triggered",
    values: &["true", "false"],
};
const P12: Prop = Prop {
    name: "instrument",
    values: &[
        "harp",
        "basedrum",
        "snare",
        "hat",
        "bass",
        "flute",
        "bell",
        "guitar",
        "chime",
        "xylophone",
        "iron_xylophone",
        "cow_bell",
        "didgeridoo",
        "bit",
        "banjo",
        "pling",
        "trumpet",
        "trumpet_exposed",
        "trumpet_oxidized",
        "trumpet_weathered",
        "zombie",
        "skeleton",
        "creeper",
        "dragon",
        "wither_skeleton",
        "piglin",
        "custom_head",
    ],
};
const P13: Prop = Prop {
    name: "note",
    values: &[
        "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
        "17", "18", "19", "20", "21", "22", "23", "24",
    ],
};
const P14: Prop = Prop {
    name: "powered",
    values: &["true", "false"],
};
const P15: Prop = Prop {
    name: "facing",
    values: &["north", "south", "west", "east"],
};
const P16: Prop = Prop {
    name: "occupied",
    values: &["true", "false"],
};
const P17: Prop = Prop {
    name: "part",
    values: &["head", "foot"],
};
const P18: Prop = Prop {
    name: "shape",
    values: &[
        "north_south",
        "east_west",
        "ascending_east",
        "ascending_west",
        "ascending_north",
        "ascending_south",
    ],
};
const P19: Prop = Prop {
    name: "extended",
    values: &["true", "false"],
};
const P20: Prop = Prop {
    name: "half",
    values: &["upper", "lower"],
};
const P21: Prop = Prop {
    name: "short",
    values: &["true", "false"],
};
const P22: Prop = Prop {
    name: "type",
    values: &["normal", "sticky"],
};
const P23: Prop = Prop {
    name: "half",
    values: &["top", "bottom"],
};
const P24: Prop = Prop {
    name: "shape",
    values: &[
        "straight",
        "inner_left",
        "inner_right",
        "outer_left",
        "outer_right",
    ],
};
const P25: Prop = Prop {
    name: "type",
    values: &["top", "bottom", "double"],
};
const P26: Prop = Prop {
    name: "unstable",
    values: &["true", "false"],
};
const P27: Prop = Prop {
    name: "slot_0_occupied",
    values: &["true", "false"],
};
const P28: Prop = Prop {
    name: "slot_1_occupied",
    values: &["true", "false"],
};
const P29: Prop = Prop {
    name: "slot_2_occupied",
    values: &["true", "false"],
};
const P30: Prop = Prop {
    name: "slot_3_occupied",
    values: &["true", "false"],
};
const P31: Prop = Prop {
    name: "slot_4_occupied",
    values: &["true", "false"],
};
const P32: Prop = Prop {
    name: "slot_5_occupied",
    values: &["true", "false"],
};
const P33: Prop = Prop {
    name: "side_chain",
    values: &["unconnected", "right", "center", "left"],
};
const P34: Prop = Prop {
    name: "age",
    values: &[
        "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
    ],
};
const P35: Prop = Prop {
    name: "east",
    values: &["true", "false"],
};
const P36: Prop = Prop {
    name: "north",
    values: &["true", "false"],
};
const P37: Prop = Prop {
    name: "south",
    values: &["true", "false"],
};
const P38: Prop = Prop {
    name: "up",
    values: &["true", "false"],
};
const P39: Prop = Prop {
    name: "west",
    values: &["true", "false"],
};
const P40: Prop = Prop {
    name: "creaking_heart_state",
    values: &["uprooted", "dormant", "awake"],
};
const P41: Prop = Prop {
    name: "natural",
    values: &["true", "false"],
};
const P42: Prop = Prop {
    name: "type",
    values: &["single", "left", "right"],
};
const P43: Prop = Prop {
    name: "east",
    values: &["up", "side", "none"],
};
const P44: Prop = Prop {
    name: "north",
    values: &["up", "side", "none"],
};
const P45: Prop = Prop {
    name: "power",
    values: &[
        "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
    ],
};
const P46: Prop = Prop {
    name: "south",
    values: &["up", "side", "none"],
};
const P47: Prop = Prop {
    name: "west",
    values: &["up", "side", "none"],
};
const P48: Prop = Prop {
    name: "age",
    values: &["0", "1", "2", "3", "4", "5", "6", "7"],
};
const P49: Prop = Prop {
    name: "moisture",
    values: &["0", "1", "2", "3", "4", "5", "6", "7"],
};
const P50: Prop = Prop {
    name: "lit",
    values: &["true", "false"],
};
const P51: Prop = Prop {
    name: "rotation",
    values: &[
        "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
    ],
};
const P52: Prop = Prop {
    name: "hinge",
    values: &["left", "right"],
};
const P53: Prop = Prop {
    name: "open",
    values: &["true", "false"],
};
include!("block_table/props_shape_to_tip.rs");
include!("block_table/blocks_air_to_lava.rs");
include!("block_table/blocks_sand_to_jungle_wood.rs");
include!("block_table/blocks_acacia_wood_to_note_block.rs");
include!("block_table/blocks_white_bed_to_gray_wool.rs");
include!("block_table/blocks_light_gray_wool_to_black_wool_slab.rs");
include!("block_table/blocks_moving_piston_to_torch.rs");
include!("block_table/blocks_wall_torch_to_poplar_wall_sign.rs");
include!("block_table/blocks_bamboo_wall_sign_to_poplar_pressure_plate.rs");
include!("block_table/blocks_bamboo_pressure_plate_to_cyan_stained_glass.rs");
include!("block_table/blocks_purple_stained_glass_to_waxed_weathered_copper_bars.rs");
include!("block_table/blocks_waxed_oxidized_copper_bars_to_water_cauldron.rs");
include!("block_table/blocks_lava_cauldron_to_potted_blue_orchid.rs");
include!("block_table/blocks_potted_allium_to_piglin_head.rs");
include!("block_table/blocks_piglin_wall_head_to_lime_stained_glass_pane.rs");
include!("block_table/blocks_pink_stained_glass_pane_to_pink_carpet.rs");
include!("block_table/blocks_gray_carpet_to_lime_wall_banner.rs");
include!("block_table/blocks_pink_wall_banner_to_smooth_stone_slab.rs");
include!("block_table/blocks_smooth_sandstone_to_purpur_stairs.rs");
include!("block_table/blocks_end_stone_bricks_to_pink_glazed_terracotta.rs");
include!("block_table/blocks_gray_glazed_terracotta_to_red_concrete_stairs.rs");
include!("block_table/blocks_black_concrete_stairs_to_dead_tube_coral_block.rs");
include!("block_table/blocks_dead_brain_coral_block_to_sea_pickle.rs");
include!("block_table/blocks_blue_ice_to_granite_wall.rs");
include!("block_table/blocks_stone_brick_wall_to_warped_wart_block.rs");
include!("block_table/blocks_warped_roots_to_test_instance_block.rs");
include!("block_table/blocks_composter_to_light_blue_candle.rs");
include!("block_table/blocks_yellow_candle_to_polished_tuff.rs");
include!("block_table/blocks_polished_tuff_slab_to_sculk_sensor.rs");
include!("block_table/blocks_calibrated_sculk_sensor_to_cut_copper_slab.rs");
include!("block_table/blocks_exposed_cut_copper_slab_to_copper_chest.rs");
include!("block_table/blocks_exposed_copper_chest_to_hanging_roots.rs");
include!("block_table/blocks_rooted_dirt_to_firefly_bush.rs");
const fn join_blocks() -> [BlockDef; 1286] {
    const PARTS: &'static [&'static [BlockDef]] = &[BLOCKS_BLOCKS_AIR_TO_LAVA, BLOCKS_BLOCKS_SAND_TO_JUNGLE_WOOD, BLOCKS_BLOCKS_ACACIA_WOOD_TO_NOTE_BLOCK, BLOCKS_BLOCKS_WHITE_BED_TO_GRAY_WOOL, BLOCKS_BLOCKS_LIGHT_GRAY_WOOL_TO_BLACK_WOOL_SLAB, BLOCKS_BLOCKS_MOVING_PISTON_TO_TORCH, BLOCKS_BLOCKS_WALL_TORCH_TO_POPLAR_WALL_SIGN, BLOCKS_BLOCKS_BAMBOO_WALL_SIGN_TO_POPLAR_PRESSURE_PLATE, BLOCKS_BLOCKS_BAMBOO_PRESSURE_PLATE_TO_CYAN_STAINED_GLASS, BLOCKS_BLOCKS_PURPLE_STAINED_GLASS_TO_WAXED_WEATHERED_COPPER_BARS, BLOCKS_BLOCKS_WAXED_OXIDIZED_COPPER_BARS_TO_WATER_CAULDRON, BLOCKS_BLOCKS_LAVA_CAULDRON_TO_POTTED_BLUE_ORCHID, BLOCKS_BLOCKS_POTTED_ALLIUM_TO_PIGLIN_HEAD, BLOCKS_BLOCKS_PIGLIN_WALL_HEAD_TO_LIME_STAINED_GLASS_PANE, BLOCKS_BLOCKS_PINK_STAINED_GLASS_PANE_TO_PINK_CARPET, BLOCKS_BLOCKS_GRAY_CARPET_TO_LIME_WALL_BANNER, BLOCKS_BLOCKS_PINK_WALL_BANNER_TO_SMOOTH_STONE_SLAB, BLOCKS_BLOCKS_SMOOTH_SANDSTONE_TO_PURPUR_STAIRS, BLOCKS_BLOCKS_END_STONE_BRICKS_TO_PINK_GLAZED_TERRACOTTA, BLOCKS_BLOCKS_GRAY_GLAZED_TERRACOTTA_TO_RED_CONCRETE_STAIRS, BLOCKS_BLOCKS_BLACK_CONCRETE_STAIRS_TO_DEAD_TUBE_CORAL_BLOCK, BLOCKS_BLOCKS_DEAD_BRAIN_CORAL_BLOCK_TO_SEA_PICKLE, BLOCKS_BLOCKS_BLUE_ICE_TO_GRANITE_WALL, BLOCKS_BLOCKS_STONE_BRICK_WALL_TO_WARPED_WART_BLOCK, BLOCKS_BLOCKS_WARPED_ROOTS_TO_TEST_INSTANCE_BLOCK, BLOCKS_BLOCKS_COMPOSTER_TO_LIGHT_BLUE_CANDLE, BLOCKS_BLOCKS_YELLOW_CANDLE_TO_POLISHED_TUFF, BLOCKS_BLOCKS_POLISHED_TUFF_SLAB_TO_SCULK_SENSOR, BLOCKS_BLOCKS_CALIBRATED_SCULK_SENSOR_TO_CUT_COPPER_SLAB, BLOCKS_BLOCKS_EXPOSED_CUT_COPPER_SLAB_TO_COPPER_CHEST, BLOCKS_BLOCKS_EXPOSED_COPPER_CHEST_TO_HANGING_ROOTS, BLOCKS_BLOCKS_ROOTED_DIRT_TO_FIREFLY_BUSH];
    let mut out = [BLOCKS_BLOCKS_AIR_TO_LAVA[0]; 1286];
    let mut n = 0usize;
    let mut p = 0usize;
    while p < PARTS.len() {
        let part = PARTS[p];
        let mut i = 0usize;
        while i < part.len() {
            out[n] = part[i];
            n += 1;
            i += 1;
        }
        p += 1;
    }
    out
}

pub static BLOCKS: [BlockDef; 1286] = join_blocks();

/// Índices en `BLOCKS` de cada tag, ordenados para la búsqueda binaria.
pub mod tag {
    pub static LOGS: &[u16] = &[
        20, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 75, 76,
        77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 952, 953, 954, 955,
        961, 962, 963, 964,
    ];
    pub static LEAVES: &[u16] = &[
        94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107,
    ];
    pub static PREVENTS_NEARBY_LEAF_DECAY: &[u16] = &[
        20, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 75, 76,
        77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 952, 953, 954, 955,
        961, 962, 963, 964,
    ];
    pub static SAPLINGS: &[u16] = &[26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 1228, 1229];
    pub static DIRT: &[u16] = &[9, 10, 1239];
    pub static SUPPORTS_BAMBOO: &[u16] = &[
        8, 9, 10, 11, 39, 40, 41, 42, 43, 62, 423, 881, 882, 1234, 1239, 1240, 1278,
    ];
    pub static SUPPORTS_VEGETATION: &[u16] = &[8, 9, 10, 11, 62, 252, 423, 1234, 1239, 1240, 1278];
    pub static SUPPORTS_SUGAR_CANE: &[u16] =
        &[8, 9, 10, 11, 39, 40, 41, 62, 423, 1234, 1239, 1240, 1278];
    pub static SUPPORTS_SUGAR_CANE_ADJACENTLY: &[u16] = &[728];
    pub static SUPPORTS_CACTUS: &[u16] = &[39, 40, 41];
    pub static MAINTAINS_FARMLAND: &[u16] = &[
        199, 202, 251, 412, 413, 414, 415, 419, 493, 494, 682, 683, 684, 685, 686, 687, 688, 689,
        690, 691, 720, 721, 723, 983, 984,
    ];
    pub static GROWS_CROPS: &[u16] = &[252];
    pub static SUPPORTS_MELON_STEM_FRUIT: &[u16] =
        &[8, 9, 10, 11, 62, 252, 423, 1234, 1239, 1240, 1278];
    pub static SUPPORTS_PUMPKIN_STEM_FRUIT: &[u16] =
        &[8, 9, 10, 11, 62, 252, 423, 1234, 1239, 1240, 1278];
    pub static INFINIBURN_OVERWORLD: &[u16] = &[334, 729];
    pub static SOUL_FIRE_BASE_BLOCKS: &[u16] = &[335, 336];
    pub static REPLACEABLE_BY_TREES: &[u16] = &[
        37, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 140, 141, 142, 143,
        145, 146, 147, 148, 200, 201, 202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 212, 213,
        214, 416, 417, 447, 611, 612, 613, 614, 615, 616, 722, 959, 960, 972, 1233, 1238, 1279,
        1281, 1282, 1285,
    ];
    pub static REPLACEABLE: &[u16] = &[
        0, 37, 38, 140, 141, 142, 143, 144, 145, 146, 147, 148, 240, 241, 325, 416, 417, 418, 579,
        615, 616, 733, 884, 885, 886, 959, 960, 972, 1233, 1238,
    ];
    pub static ICE: &[u16] = &[326, 610, 728, 879];
    pub static FIRE: &[u16] = &[240, 241];
    pub static BUTTONS: &[u16] = &[
        324, 495, 496, 497, 498, 499, 500, 501, 502, 503, 504, 505, 987, 988, 1029,
    ];
    pub static STONE_BUTTONS: &[u16] = &[324, 1029];
    pub static PRESSURE_PLATES: &[u16] = &[
        307, 309, 310, 311, 312, 313, 314, 315, 316, 317, 318, 319, 524, 525, 977, 978, 1028,
    ];
    pub static STONE_PRESSURE_PLATES: &[u16] = &[307, 1028];
    pub static DOORS: &[u16] = &[
        265, 308, 702, 703, 704, 705, 706, 707, 708, 709, 710, 711, 989, 990, 1166, 1167, 1168,
        1169, 1170, 1171, 1172, 1173,
    ];
    pub static TRAPDOORS: &[u16] = &[
        365, 366, 367, 368, 369, 370, 371, 372, 373, 374, 375, 580, 981, 982, 1174, 1175, 1176,
        1177, 1178, 1179, 1180, 1181,
    ];
    pub static FENCE_GATES: &[u16] = &[
        419, 682, 683, 684, 685, 686, 687, 688, 689, 690, 691, 983, 984,
    ];
    pub static MOB_INTERACTABLE_DOORS: &[u16] = &[
        265, 702, 703, 704, 705, 706, 707, 708, 709, 710, 711, 989, 990, 1166, 1167, 1168, 1169,
        1170, 1171, 1172, 1173,
    ];
}
