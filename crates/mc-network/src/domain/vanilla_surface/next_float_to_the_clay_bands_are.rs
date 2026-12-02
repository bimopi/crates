
impl PositionalRandom {
    fn next_float(&mut self) -> f32 {
        self.source.next_float()
    }

    fn next_double(&mut self) -> f64 {
        self.source.next_double()
    }
}

/// El sistema de superficie: sus ruidos, las bandas de arcilla y el recorrido de columnas.
pub struct SurfaceSystem {
    min_y: i32,
    max_y: i32,
    sea_level: i32,
    surface_noise: Arc<NormalNoise>,
    surface_secondary_noise: Arc<NormalNoise>,
    clay_offset_noise: Arc<NormalNoise>,
    clay_bands: [i32; 192],
    noise_random: XoroshiroPositionalFactory,
    ore_random: XoroshiroPositionalFactory,
}

impl SurfaceSystem {
    /// Crea el sistema con la semilla del mundo y el registro de bloques.
    pub fn new(
        worldgen: &VanillaWorldgen,
        blocks: &BlockStates,
        min_y: i32,
        max_y: i32,
        sea_level: i32,
    ) -> Result<Self, String> {
        let noise_random = worldgen.positional_state();
        let surface_noise = worldgen.noise("minecraft:surface");
        let surface_secondary_noise = worldgen.noise("minecraft:surface_secondary");
        let clay_offset_noise = worldgen.noise("minecraft:clay_bands_offset");
        let mut band_random = noise_random.from_hash_of("minecraft:clay_bands");
        let clay_bands = generate_bands(&mut band_random, blocks)?;
        let ore_random = worldgen
            .positional_state()
            .from_hash_of("minecraft:ore")
            .fork_positional();
        Ok(Self {
            min_y,
            max_y,
            sea_level,
            surface_noise,
            surface_secondary_noise,
            clay_offset_noise,
            clay_bands,
            noise_random,
            ore_random,
        })
    }

    fn noise(noise: &NormalNoise, context: &SurfaceContext, is_3d: bool) -> f64 {
        let y = if is_3d {
            f64::from(context.block_y)
        } else {
            0.0
        };
        f64::from(noise.get(f64::from(context.block_x), y, f64::from(context.block_z)))
    }

    fn ore_random(&self, x: i32, y: i32, z: i32) -> PositionalRandom {
        PositionalRandom {
            source: self.ore_random.at(x, y, z),
        }
    }

    /// `MaterialSystem.getSurfaceDepth`: la profundidad superficial de una columna.
    pub fn surface_depth(&self, x: i32, z: i32) -> i32 {
        let noise = f64::from(self.surface_noise.get(f64::from(x), 0.0, f64::from(z)));
        let mut random = PositionalRandom {
            source: self.noise_random.at(x, 0, z),
        };
        (noise * 2.75 + 3.0 + random.next_double() * 0.25) as i32
    }

    fn surface_secondary(&self, x: i32, z: i32) -> f64 {
        f64::from(
            self.surface_secondary_noise
                .get(f64::from(x), 0.0, f64::from(z)),
        )
    }

    fn band(&self, x: i32, y: i32, z: i32) -> i32 {
        let offset = (f64::from(self.clay_offset_noise.get(f64::from(x), 0.0, f64::from(z))) * 4.0)
            .round() as i32;
        let index =
            (y + offset + self.clay_bands.len() as i32).rem_euclid(self.clay_bands.len() as i32);
        self.clay_bands[index as usize]
    }

    pub fn sea_level(&self) -> i32 {
        self.sea_level
    }

    /// `MaterialSystem.buildSurface`: reescribe la superficie de las 16×16 columnas del chunk.
    pub fn build_surface(&self, rule: &Rule, world: &mut impl SurfaceWorld) {
        let min_x = world.chunk_min_x();
        let min_z = world.chunk_min_z();
        let end_y = world.min_y();
        for x in 0..16i32 {
            for z in 0..16i32 {
                let block_x = min_x + x;
                let block_z = min_z + z;
                let height = world.surface_height(block_x, block_z) + 1;
                let gradient_x = world.surface_height(min_x + (x + 1).min(15), block_z)
                    - world.surface_height(min_x + (x - 1).max(0), block_z);
                let gradient_z = world.surface_height(block_x, min_z + (z + 1).min(15))
                    - world.surface_height(block_x, min_z + (z - 1).max(0));
                let surface_depth = self.surface_depth(block_x, block_z);
                let preliminary = world.preliminary_surface_level(block_x, block_z);
                let mut context = SurfaceContext {
                    surface_depth,
                    surface_secondary: self.surface_secondary(block_x, block_z),
                    min_surface_level: preliminary + surface_depth - 8,
                    surface_gradient_x: gradient_x,
                    surface_gradient_z: gradient_z,
                    water_height: i32::MIN,
                    stone_depth_above: 0,
                    stone_depth_below: 0,
                    block_x,
                    block_y: height,
                    block_z,
                };
                let mut stone_above = 0;
                let mut water_height = i32::MIN;
                let mut next_ceiling_stone_y = i32::MAX;
                let mut y = height;
                while y >= end_y {
                    let old = world.block(block_x, y, block_z);
                    if old == 0 {
                        stone_above = 0;
                        water_height = i32::MIN;
                    } else if super::fluid::is_fluid(old) {
                        if water_height == i32::MIN {
                            water_height = y + 1;
                        }
                    } else {
                        if next_ceiling_stone_y >= y {
                            next_ceiling_stone_y = WAY_BELOW_MIN_Y;
                            let mut lookahead = y - 1;
                            while lookahead >= end_y - 1 {
                                let next = world.block(block_x, lookahead, block_z);
                                if next == 0 || super::fluid::is_fluid(next) {
                                    next_ceiling_stone_y = lookahead + 1;
                                    break;
                                }
                                lookahead -= 1;
                            }
                        }
                        stone_above += 1;
                        context.block_y = y;
                        context.stone_depth_above = stone_above;
                        context.stone_depth_below = y - next_ceiling_stone_y + 1;
                        context.water_height = water_height;
                        if y >= self.min_y && y <= self.max_y {
                            if let Some(state) = rule.try_apply(&mut context, self, world) {
                                world.set_block(block_x, y, block_z, state);
                            }
                        }
                    }
                    y -= 1;
                }
            }
        }
    }
}

/// Las bandas de arcilla de las tierras baldías (`MaterialSystem.generateBands`).
fn generate_bands(
    random: &mut XoroshiroRandomSource,
    blocks: &BlockStates,
) -> Result<[i32; 192], String> {
    let terracotta = blocks.resolve("minecraft:terracotta")?;
    let orange = blocks.resolve("minecraft:orange_terracotta")?;
    let yellow = blocks.resolve("minecraft:yellow_terracotta")?;
    let brown = blocks.resolve("minecraft:brown_terracotta")?;
    let red = blocks.resolve("minecraft:red_terracotta")?;
    let white = blocks.resolve("minecraft:white_terracotta")?;
    let light_gray = blocks.resolve("minecraft:light_gray_terracotta")?;

    let mut bands = [terracotta; 192];
    let mut i = 0;
    while i < bands.len() {
        i += next_int(random, 5) as usize + 1;
        if i < bands.len() {
            bands[i] = orange;
        }
    }
    make_bands(random, &mut bands, 1, yellow);
    make_bands(random, &mut bands, 2, brown);
    make_bands(random, &mut bands, 1, red);
    let white_count = next_range(random, 9, 15);
    let mut placed = 0;
    let mut start = 0usize;
    while placed < white_count && start < bands.len() {
        bands[start] = white;
        if start > 0 && next_bool(random) {
            bands[start - 1] = light_gray;
        }
        if start + 1 < bands.len() && next_bool(random) {
            bands[start + 1] = light_gray;
        }
        start += next_int(random, 16) as usize + 4;
        placed += 1;
    }
    Ok(bands)
}

fn next_int(random: &mut XoroshiroRandomSource, bound: i32) -> i32 {
    random.next_int_bounded(bound)
}

fn next_range(random: &mut XoroshiroRandomSource, min: i32, max: i32) -> i32 {
    min + random.next_int_bounded(max - min + 1)
}

fn next_bool(random: &mut XoroshiroRandomSource) -> bool {
    random.next_long() & 1 != 0
}

/// `MaterialSystem.makeBands`: pinta bandas de un color en posiciones al azar.
fn make_bands(
    random: &mut XoroshiroRandomSource,
    bands: &mut [i32; 192],
    base_width: i32,
    state: i32,
) {
    let band_count = next_range(random, 6, 15);
    for _ in 0..band_count {
        let width = base_width + next_int(random, 3);
        let start = next_int(random, 192);
        for offset in 0..width {
            let index = (start + offset) as usize;
            if index < bands.len() {
                bands[index] = state;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La carpeta de datos del juego, o `None` si no hay ninguna configurada.
    fn data_root() -> Option<std::path::PathBuf> {
        crate::adapters::data_pack::game_data_dir()
    }

    #[test]
    fn block_states_resolve_with_and_without_properties() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let blocks = BlockStates::load(&root.join("blocks.json")).expect("registro de bloques");
        assert_eq!(blocks.resolve("minecraft:stone").unwrap(), 1);
        assert_eq!(blocks.resolve("minecraft:grass_block").unwrap(), 9);
        assert_eq!(
            blocks.resolve("minecraft:grass_block[snowy=true]").unwrap(),
            8
        );
        assert_eq!(
            blocks
                .resolve("minecraft:grass_block[snowy=false]")
                .unwrap(),
            9
        );
        assert!(blocks.resolve("minecraft:no_existe").is_err());
    }

    #[test]
    fn the_overworld_surface_tree_resolves() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let blocks = BlockStates::load(&root.join("blocks.json")).expect("registro de bloques");
        let worldgen = VanillaWorldgen::load(&root, 12_345).expect("generador de vanilla");
        let rules = SurfaceRules::load(&root, "overworld", &blocks, &worldgen)
            .expect("reglas del overworld");
        assert!(matches!(rules.rule, Rule::Sequence(_)));
    }

    #[test]
    fn the_clay_bands_are_deterministic() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let blocks = BlockStates::load(&root.join("blocks.json")).expect("registro de bloques");
        let factory = XoroshiroRandomSource::new(99).fork_positional();
        let first =
            generate_bands(&mut factory.from_hash_of("minecraft:clay_bands"), &blocks).unwrap();
        let factory = XoroshiroRandomSource::new(99).fork_positional();
        let second =
            generate_bands(&mut factory.from_hash_of("minecraft:clay_bands"), &blocks).unwrap();
        assert_eq!(first, second);
    }
}
