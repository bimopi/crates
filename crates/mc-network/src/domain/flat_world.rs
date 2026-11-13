pub const MIN_Y: i32 = -64;
pub const WORLD_HEIGHT: usize = 384;
pub const SECTION_COUNT: usize = WORLD_HEIGHT / 16;
pub const LIGHT_SECTION_COUNT: usize = SECTION_COUNT + 2;
pub const FLOOR_TOP_Y: i32 = 63;
pub const VIEW_RADIUS: i32 = 2;

pub const BLOCK_STATE_AIR: i32 = 0;
pub const BLOCK_STATE_STONE: i32 = 1;

pub const DIMENSION_KEY: &str = "minecraft:overworld";
pub const DIMENSION_TYPE_REGISTRY: &str = "minecraft:dimension_type";
pub const OVERWORLD_DIMENSION_TYPE: &str = "minecraft:overworld";
pub const BIOME_REGISTRY: &str = "minecraft:worldgen/biome";
pub const PLAINS_BIOME: &str = "minecraft:plains";

pub fn default_block_state(y: i32) -> i32 {
    if y >= MIN_Y && y <= FLOOR_TOP_Y {
        BLOCK_STATE_STONE
    } else {
        BLOCK_STATE_AIR
    }
}
