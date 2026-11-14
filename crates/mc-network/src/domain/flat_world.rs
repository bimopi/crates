pub const MIN_Y: i32 = -64;
pub const WORLD_HEIGHT: usize = 384;
pub const SECTION_COUNT: usize = WORLD_HEIGHT / 16;
pub const LIGHT_SECTION_COUNT: usize = SECTION_COUNT + 2;
pub const FLOOR_TOP_Y: i32 = 63;
/// Radio máximo de chunks, el valor por defecto de vanilla (iew-distance 10).
pub const MAX_VIEW_DISTANCE: i32 = 10;

/// Chunk de una coordenada de bloque. Los negativos usan división hacia menos infinito, como el cliente.
pub fn chunk_coord(block: f64) -> i32 {
    block.div_euclid(16.0) as i32
}

pub fn chunks_around(center_x: i32, center_z: i32, radius: i32) -> Vec<(i32, i32)> {
    let mut chunks = Vec::with_capacity(((radius * 2 + 1) * (radius * 2 + 1)) as usize);
    for x in (center_x - radius)..=(center_x + radius) {
        for z in (center_z - radius)..=(center_z + radius) {
            chunks.push((x, z));
        }
    }
    chunks
}

pub const BLOCK_STATE_AIR: i32 = 0;
pub const BLOCK_STATE_STONE: i32 = 1;

pub const DIMENSION_KEY: &str = "minecraft:overworld";
pub const DIMENSION_TYPE_REGISTRY: &str = "minecraft:dimension_type";
pub const OVERWORLD_DIMENSION_TYPE: &str = "minecraft:overworld";
pub const BIOME_REGISTRY: &str = "minecraft:worldgen/biome";
pub const PLAINS_BIOME: &str = "minecraft:plains";

pub fn default_block_state(y: i32) -> i32 {
    if (MIN_Y..=FLOOR_TOP_Y).contains(&y) {
        BLOCK_STATE_STONE
    } else {
        BLOCK_STATE_AIR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_coord_matches_block_sections() {
        assert_eq!(chunk_coord(0.5), 0);
        assert_eq!(chunk_coord(15.9), 0);
        assert_eq!(chunk_coord(16.0), 1);
        assert_eq!(chunk_coord(-0.1), -1);
        assert_eq!(chunk_coord(-16.0), -1);
        assert_eq!(chunk_coord(-16.1), -2);
    }

    #[test]
    fn view_is_a_square_around_the_player() {
        let chunks = chunks_around(3, -1, 2);
        assert_eq!(chunks.len(), 25);
        assert!(chunks.contains(&(3, -1)));
        assert!(chunks.contains(&(1, -3)));
        assert!(chunks.contains(&(5, 1)));
        assert!(!chunks.contains(&(6, -1)));
    }
}
