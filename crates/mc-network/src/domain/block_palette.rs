/// IDs de estado de bloque tomados del servidor oficial 26.3.
pub const BLOCKS: &[(&str, i32)] = &[
    ("stone", 1),
    ("grass_block", 9),
    ("dirt", 10),
    ("cobblestone", 14),
    ("oak_planks", 15),
    ("bedrock", 88),
    ("sand", 121),
    ("white_wool", 127),
    ("oak_log", 140),
    ("glass", 661),
    ("sandstone", 677),
    ("obsidian", 2409),
    ("gold_block", 3830),
    ("bricks", 3832),
    ("netherrack", 4925),
    ("diamond_block", 6865),
    ("glowstone", 8686),
    ("coal_block", 14760),
];

pub fn state_for(name: &str) -> Option<i32> {
    BLOCKS.iter().find(|(candidate, _)| *candidate == name).map(|(_, state)| *state)
}

pub fn names() -> Vec<&'static str> {
    BLOCKS.iter().map(|(name, _)| *name).collect()
}
