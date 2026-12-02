
/// Estado de un bloque dentro de su columna, sin árboles ni plantas.
/// Esas van en la decoración del chunk y no se guardan como cambios del jugador.
pub fn block_in_column(column: Column, y: i32) -> i32 {
    block_at(column, 0, y, 0)
}

/// Igual que `block_in_column`, con la posición horizontal: la bedrock y la pizarra
/// no son una lámina plana, dependen de la columna.
pub fn block_at(column: Column, x: i32, y: i32, z: i32) -> i32 {
    if !(MIN_Y..MIN_Y + WORLD_HEIGHT as i32).contains(&y) {
        return BLOCK_STATE_AIR;
    }
    // El mundo plano de los tests es llanura a la altura del mar. Una playa real
    // a esa altura es arena: si el atajo cogiera todo lo que no está sumergido,
    // el anillo que levanta el océano junto al spawn saldría de piedra.
    if column.biome == Biome::Plains && column.height <= FLOOR_TOP_Y {
        return if y <= column.height {
            BLOCK_STATE_STONE
        } else {
            BLOCK_STATE_AIR
        };
    }
    // Bedrock en las cinco capas del fondo, maciza en la última. Encima, pizarra
    // hasta y = 0 y una mezcla con piedra hasta y = 8. El resto del interior es piedra.
    if gradient(x, y, z, MIN_Y, BEDROCK_SPIKE_TOP + 1, 11) {
        return BEDROCK;
    }
    if gradient(x, y, z, DEEPSLATE_SOLID_TOP, DEEPSLATE_FADE_TOP + 1, 12) {
        return DEEPSLATE;
    }
    if y <= DEEP_STONE_TOP {
        return default_block_state(y);
    }
    if y > column.height {
        if column.biome.submerged() && y <= SEA_LEVEL {
            return if y == SEA_LEVEL && column.biome.icy_cap() {
                ICE
            } else {
                fluid::WATER
            };
        }
        return BLOCK_STATE_AIR;
    }
    if column.biome.badlands() {
        if column.biome == Biome::WoodedBadlands && y == column.height {
            return COARSE_DIRT;
        }
        if y == column.height {
            return RED_SAND;
        }
        if y > column.height - 18 {
            return TERRACOTTA[y.rem_euclid(TERRACOTTA.len() as i32) as usize];
        }
        return BLOCK_STATE_STONE;
    }
    if y == column.height {
        column.biome.surface()
    } else if y >= column.height - TOPSOIL_DEPTH {
        column.biome.soil()
    } else {
        BLOCK_STATE_STONE
    }
}

/// `y` donde se para un jugador que pisa la columna: encima de su superficie sólida.
pub fn standing_y(column: Column) -> f64 {
    f64::from(column.height + 1)
}

/// Punto de aparición por defecto: encima de la superficie del origen.
pub fn spawn_height() -> i32 {
    column(0, 0).height + 1
}

/// Mezcla de 64 bits de una celda. La usan el ruido y la decoración.
pub(crate) fn mix(x: i32, z: i32, salt: u64) -> u64 {
    let mut hash = SEED
        ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ u64::from(x as u32).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ u64::from(z as u32).wrapping_mul(0x1656_67B1_9E37_79F9);
    hash = (hash ^ (hash >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    hash = (hash ^ (hash >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    hash ^ (hash >> 31)
}

/// Gradiente vertical del overworld: seguro por debajo de `true_at`, imposible
/// desde `false_at`, y entre medias cada vez menos probable.
fn gradient(x: i32, y: i32, z: i32, true_at: i32, false_at: i32, salt: u64) -> bool {
    if y <= true_at {
        return true;
    }
    if y >= false_at {
        return false;
    }
    let span = (false_at - true_at) as u64;
    let toward_true = (false_at - y) as u64;
    mix(x, z, salt ^ u64::from(y as u32).wrapping_mul(0x9E37_79B9)) % span < toward_true
}

fn dist2(x: i32, z: i32) -> i64 {
    let (x, z) = (i64::from(x), i64::from(z));
    x * x + z * z
}

fn sample(x: i32, z: i32, scale: f64, salt: u64) -> f64 {
    fractal(f64::from(x), f64::from(z), scale, salt)
}

fn pick_biome(x: i32, z: i32) -> Biome {
    let continental = sample(x, z, 280.0, 3);
    let temperature = sample(x, z, CLIMATE_SCALE, 4);
    let humidity = sample(x, z, CLIMATE_SCALE, 5);
    let mountain = sample(x, z, MOUNTAIN_SCALE, 8);
    let river = sample(x, z, 130.0, 7).abs();

    if continental < -0.42 {
        return deep_ocean(temperature);
    }
    if continental < -0.11 {
        return ocean(temperature);
    }
    if continental < -0.06 {
        return coast(temperature, sample(x, z, 170.0, 6));
    }
    if river < 0.05 && continental < 0.62 {
        return if temperature < -0.35 {
            Biome::FrozenRiver
        } else {
            Biome::River
        };
    }
    if mountain > MOUNTAIN_FROM {
        return if temperature < -0.1 {
            Biome::SnowySlopes
        } else {
            Biome::StonyPeaks
        };
    }
    land(temperature, humidity)
}
fn deep_ocean(temperature: f64) -> Biome {
    if temperature < -0.35 {
        Biome::DeepFrozenOcean
    } else if temperature < -0.08 {
        Biome::DeepColdOcean
    } else if temperature > 0.35 {
        Biome::DeepLukewarmOcean
    } else {
        Biome::DeepOcean
    }
}

fn ocean(temperature: f64) -> Biome {
    if temperature < -0.42 {
        Biome::FrozenOcean
    } else if temperature < -0.12 {
        Biome::ColdOcean
    } else if temperature > 0.48 {
        Biome::WarmOcean
    } else if temperature > 0.22 {
        Biome::LukewarmOcean
    } else {
        Biome::Ocean
    }
}

fn coast(temperature: f64, weird: f64) -> Biome {
    if weird > 0.4 {
        Biome::StonyShore
    } else if temperature < -0.25 {
        Biome::SnowyBeach
    } else {
        Biome::Beach
    }
}

/// Bioma de tierra según clima y humedad, en zonas grandes y continuas: frío al norte
/// (nieve y taiga), templado en medio (llanura y bosque, abedules en lo húmedo), y calor
/// al sur (desierto, sabana y jungla). Las montañas se deciden antes, en `pick_biome`.
fn land(temperature: f64, humidity: f64) -> Biome {
    if temperature < -0.35 {
        return if humidity < 0.0 {
            Biome::SnowyPlains
        } else if temperature < -0.55 {
            Biome::SnowyTaiga
        } else {
            Biome::Taiga
        };
    }
    if temperature < 0.3 {
        return if humidity < 0.2 {
            Biome::Plains
        } else if humidity < 0.5 || temperature < -0.05 {
            Biome::Forest
        } else {
            Biome::BirchForest
        };
    }
    if humidity < -0.2 {
        return Biome::Desert;
    }
    if humidity < 0.2 {
        return Biome::Savanna;
    }
    if temperature > 0.5 && humidity > 0.45 {
        return Biome::Jungle;
    }
    Biome::Forest
}

/// Escala y altura de las montañas. Suben de forma continua desde su borde, sin escalón.
const MOUNTAIN_SCALE: f64 = 400.0;
const MOUNTAIN_FROM: f64 = 0.52;
const MOUNTAIN_FULL: f64 = 0.85;
const MOUNTAIN_HEIGHT: f64 = 30.0;

fn raw_height(biome: Biome, x: i32, z: i32) -> i32 {
    let relief = (sample(x, z, RELIEF_SCALE, 2) + 1.0) * 0.5;
    let uplift = smoothstep(
        MOUNTAIN_FROM,
        MOUNTAIN_FULL,
        sample(x, z, MOUNTAIN_SCALE, 8),
    );
    let mut height = match biome {
        Biome::DeepOcean
        | Biome::DeepColdOcean
        | Biome::DeepLukewarmOcean
        | Biome::DeepFrozenOcean => 51 + (relief * 3.0) as i32,
        Biome::Ocean
        | Biome::ColdOcean
        | Biome::LukewarmOcean
        | Biome::WarmOcean
        | Biome::FrozenOcean => 51 + (relief * 7.0) as i32,
        Biome::River | Biome::FrozenRiver => 58,
        Biome::Beach | Biome::SnowyBeach | Biome::StonyShore => BASE_HEIGHT + (relief * 2.0) as i32,
        Biome::Swamp | Biome::MangroveSwamp => 61 + (relief * 2.0) as i32,
        _ => {
            BASE_HEIGHT
                + (relief * land_amplitude(biome)) as i32
                + (uplift * MOUNTAIN_HEIGHT) as i32
        }
    };
    if biome.deep() {
        height = height.min(56);
    }
    height.clamp(51, 150)
}

/// Cuánto ondula el terreno de cada bioma de tierra, en bloques.
fn land_amplitude(biome: Biome) -> f64 {
    match biome {
        Biome::SnowyPlains => 2.0,
        Biome::Plains | Biome::Desert => 3.0,
        Biome::Savanna => 4.0,
        Biome::Forest | Biome::BirchForest => 5.0,
        Biome::SnowySlopes | Biome::StonyPeaks => 22.0,
        _ => 6.0,
    }
}

/// Interpolación suave de 0 a 1 entre `edge0` y `edge1`.
fn smoothstep(edge0: f64, edge1: f64, value: f64) -> f64 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Acerca el fondo del mar a la orilla según nos acercamos a la llanura de aparición.
fn raise_shelf(height: i32, away: i64) -> i32 {
    if height >= SEA_LEVEL {
        return height;
    }
    let dist = (away as f64).sqrt();
    if dist <= SPAWN_RADIUS as f64 || dist >= SHELF_RADIUS {
        return height;
    }
    let t = (dist - SPAWN_RADIUS as f64) / (SHELF_RADIUS - SPAWN_RADIUS as f64);
    (f64::from(SEA_LEVEL) + (f64::from(height) - f64::from(SEA_LEVEL)) * t).round() as i32
}

/// Ruido de valor con interpolación suave, en [-1, 1].
fn value_noise(x: f64, z: f64, salt: u64) -> f64 {
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (x - x0, z - z0);
    let (ix, iz) = (x0 as i32, z0 as i32);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sz = fz * fz * (3.0 - 2.0 * fz);
    let a = lattice(ix, iz, salt);
    let b = lattice(ix + 1, iz, salt);
    let c = lattice(ix, iz + 1, salt);
    let d = lattice(ix + 1, iz + 1, salt);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sz
}

/// Valor aleatorio de una celda de la rejilla, en [-1, 1].
fn lattice(x: i32, z: i32, salt: u64) -> f64 {
    (mix(x, z, salt) >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// Tres octavas de ruido de valor, normalizadas a [-1, 1].
fn fractal(x: f64, z: f64, scale: f64, salt: u64) -> f64 {
    let mut total = 0.0;
    let mut weight = 0.0;
    let mut amplitude = 1.0;
    let mut frequency = 1.0;
    for octave in 0..3u64 {
        total += amplitude
            * value_noise(
                x * frequency / scale,
                z * frequency / scale,
                salt * 8 + octave,
            );
        weight += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    total / weight
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_column_always_comes_out_the_same() {
        assert_eq!(column(5, 7), column(5, 7));
        assert_eq!(column(-300, 41), column(-300, 41));
    }

    #[test]
    fn heights_stay_inside_the_world_and_spawn_is_plains() {
        for x in (-400..400).step_by(37) {
            for z in (-400..400).step_by(41) {
                let column = column(x, z);
                assert!(column.height >= 51, "altura {}", column.height);
                assert!(column.height <= 150, "altura {}", column.height);
                assert!(column.sky_top >= column.height);
                if dist2(x, z) <= 48 * 48 {
                    assert_eq!(column.biome, Biome::Plains);
                    assert!(column.height >= BASE_HEIGHT && column.height <= BASE_HEIGHT + 6);
                }
            }
        }
    }

    #[test]
    fn the_map_has_the_real_biomes() {
        let mut seen = std::collections::HashSet::new();
        for x in (-2400..2400).step_by(48) {
            for z in (-2400..2400).step_by(48) {
                seen.insert(column(x, z).biome);
            }
        }
        assert!(seen.len() >= 8, "biomas vistos: {seen:?}");
        assert!(seen.contains(&Biome::Plains));
    }

    #[test]
    fn every_biome_name_is_unique_and_real() {
        let mut names = std::collections::HashSet::new();
        for biome in Biome::ALL {
            let name = biome.registry_name();
            assert!(name.starts_with("minecraft:"));
            assert!(names.insert(name), "nombre repetido {name}");
        }
        assert_eq!(names.len(), Biome::ALL.len());
    }

    #[test]
    fn layers_go_surface_then_topsoil_then_stone_then_air() {
        let plains = Column::new(70, Biome::Plains);
        assert_eq!(block_in_column(plains, 70), GRASS_BLOCK);
        assert_eq!(block_in_column(plains, 68), DIRT);
        assert_eq!(block_in_column(plains, 66), BLOCK_STATE_STONE);
        assert_eq!(block_in_column(plains, 71), BLOCK_STATE_AIR);
        assert_eq!(block_in_column(plains, 63), BLOCK_STATE_STONE);
        assert_eq!(block_in_column(plains, -64), BEDROCK);
        assert_eq!(block_in_column(plains, 0), DEEPSLATE);
        assert_eq!(block_in_column(plains, 8), BLOCK_STATE_STONE);
        assert_eq!(block_in_column(plains, -59), DEEPSLATE);
        let mut bedrock = 0;
        let mut deepslate = 0;
        for x in 0..200 {
            match block_at(plains, x, -60, 3) {
                BEDROCK => bedrock += 1,
                DEEPSLATE => deepslate += 1,
                other => panic!("capa de bedrock inesperada {other}"),
            }
        }
        assert!(
            bedrock > 0 && deepslate > 0,
            "bedrock {bedrock}, pizarra {deepslate}"
        );
    }

    #[test]
    fn the_desert_is_sand_all_the_way_down_to_the_stone() {
        let desert = Column::new(66, Biome::Desert);
        assert_eq!(block_in_column(desert, 66), SAND);
        assert_eq!(block_in_column(desert, 64), SAND);
        assert_eq!(block_in_column(desert, 62), BLOCK_STATE_STONE);
    }

    #[test]
    fn oceans_fill_with_water_up_to_sea_level_and_frozen_ones_ice_over() {
        let ocean = Column::new(55, Biome::Ocean);
        assert_eq!(block_in_column(ocean, 55), GRAVEL);
        assert_eq!(block_in_column(ocean, 60), fluid::WATER);
        assert_eq!(block_in_column(ocean, SEA_LEVEL), fluid::WATER);
        assert_eq!(block_in_column(ocean, SEA_LEVEL + 1), BLOCK_STATE_AIR);
        assert_eq!(block_in_column(ocean, DEEP_STONE_TOP), BLOCK_STATE_STONE);
        let frozen = Column::new(55, Biome::FrozenOcean);
        assert_eq!(block_in_column(frozen, SEA_LEVEL), ICE);
        assert_eq!(block_in_column(frozen, SEA_LEVEL - 1), fluid::WATER);
    }

    #[test]
    fn badlands_are_red_sand_over_terracotta_bands() {
        let badlands = Column::new(80, Biome::Badlands);
        assert_eq!(block_in_column(badlands, 80), RED_SAND);
        assert_ne!(block_in_column(badlands, 76), RED_SAND);
        assert_ne!(block_in_column(badlands, 76), BLOCK_STATE_STONE);
        assert_eq!(block_in_column(badlands, 50), BLOCK_STATE_STONE);
    }

    #[test]
    fn a_flat_column_stays_stone_up_to_its_height() {
        let flat = Column::new(FLOOR_TOP_Y, Biome::Plains);
        assert_eq!(block_in_column(flat, FLOOR_TOP_Y), BLOCK_STATE_STONE);
        assert_eq!(block_in_column(flat, FLOOR_TOP_Y + 1), BLOCK_STATE_AIR);
    }

    #[test]
    fn a_beach_at_sea_level_is_sand() {
        let beach = Column::new(SEA_LEVEL - 1, Biome::Beach);
        assert_eq!(block_in_column(beach, SEA_LEVEL - 1), SAND);
        assert_eq!(block_in_column(beach, SEA_LEVEL), BLOCK_STATE_AIR);
        let snowy = Column::new(SEA_LEVEL, Biome::SnowyBeach);
        assert_eq!(block_in_column(snowy, SEA_LEVEL), SAND);
    }

    #[test]
    fn the_spawn_point_is_above_the_ground() {
        assert!(spawn_height() > FLOOR_TOP_Y);
        assert_eq!(spawn_height(), column(0, 0).height + 1);
    }

    #[test]
    fn neighbouring_columns_never_jump_a_cliff() {
        // Un paseo de 1.000 bloques lejos del spawn: el terreno cambia poco de un bloque al siguiente.
        let mut previous = column(300, 500);
        let mut worst = 0;
        for x in 301..1300 {
            let current = column(x, 500);
            worst = worst.max((current.height - previous.height).abs());
            previous = current;
        }
        assert!(worst <= 12, "salto de {worst} bloques entre vecinos");
    }
}
