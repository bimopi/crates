//! Grupo de sonido de un bloque (`SoundType` de `Blocks.java`) para el sonido de
//! colocarlo. Romperlo no hace falta: el evento de nivel 2001 ya trae el sonido y los
//! trozos, y el cliente los saca del estado del bloque. Aquí se deduce del nombre del
//! objeto, con los grupos más comunes; lo demás suena a piedra.

/// Sonido de colocar el bloque de ese objeto (`block.<grupo>.place`).
pub fn place_sound(item_name: &str) -> &'static str {
    let name = item_name.strip_prefix("minecraft:").unwrap_or(item_name);
    let has = |part: &str| name.contains(part);
    if has("wool") || has("carpet") {
        "minecraft:block.wool.place"
    } else if has("glass") || name == "glowstone" || has("sea_lantern") {
        "minecraft:block.glass.place"
    } else if has("leaves")
        || name == "grass_block"
        || has("sapling")
        || name == "short_grass"
        || name == "tall_grass"
        || name == "fern"
        || name == "hay_block"
        || name == "moss_block"
    {
        "minecraft:block.grass.place"
    } else if name == "sand" || name == "red_sand" || has("concrete_powder") || name == "soul_sand"
    {
        "minecraft:block.sand.place"
    } else if name == "gravel"
        || name == "dirt"
        || name == "coarse_dirt"
        || name == "farmland"
        || name == "clay"
        || name == "rooted_dirt"
        || name == "podzol"
        || name == "mycelium"
    {
        "minecraft:block.gravel.place"
    } else if has("snow") {
        "minecraft:block.snow.place"
    } else if has("planks")
        || has("_log")
        || has("_wood")
        || has("fence")
        || (has("door") && !has("iron"))
        || has("sign")
        || name == "chest"
        || name == "barrel"
        || name == "crafting_table"
        || name == "bookshelf"
        || has("_stairs")
            && (has("oak")
                || has("spruce")
                || has("birch")
                || has("jungle")
                || has("acacia")
                || has("cherry")
                || has("mangrove")
                || has("bamboo")
                || has("crimson")
                || has("warped"))
    {
        "minecraft:block.wood.place"
    } else if has("iron_block")
        || has("anvil")
        || name == "iron_door"
        || name == "iron_trapdoor"
        || name == "hopper"
        || name == "cauldron"
    {
        "minecraft:block.metal.place"
    } else if has("deepslate") {
        "minecraft:block.deepslate.place"
    } else if name == "torch" || name == "wall_torch" {
        "minecraft:block.wood.place"
    } else if has("flower") || name == "dandelion" || name == "poppy" || has("tulip") {
        "minecraft:block.grass.place"
    } else {
        "minecraft:block.stone.place"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_blocks_get_their_material_sound() {
        assert_eq!(place_sound("white_wool"), "minecraft:block.wool.place");
        assert_eq!(place_sound("oak_planks"), "minecraft:block.wood.place");
        assert_eq!(place_sound("minecraft:sand"), "minecraft:block.sand.place");
        assert_eq!(place_sound("dirt"), "minecraft:block.gravel.place");
        assert_eq!(place_sound("glass_pane"), "minecraft:block.glass.place");
        assert_eq!(place_sound("cobblestone"), "minecraft:block.stone.place");
    }
}
