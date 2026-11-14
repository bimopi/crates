use super::flat_world::{default_block_state, BLOCK_STATE_AIR, BLOCK_STATE_STONE, FLOOR_TOP_Y};

/// Semilla fija hasta que exista configuración. Con la misma semilla el terreno sale igual,
/// así que no se guarda: solo se guardan los bloques cambiados encima.
const SEED: u64 = 0x5EED_0C0F_FEE1_2026;
/// La superficie generada empieza justo encima del suelo de piedra, que llega a 63.
const BASE_HEIGHT: i32 = FLOOR_TOP_Y + 1;
/// Escala en bloques del ruido del clima (qué bioma) y del relieve (cuán alto).
const CLIMATE_SCALE: f64 = 192.0;
const RELIEF_SCALE: f64 = 48.0;
/// Por encima de este valor del clima es desierto; por debajo, llanura nevada.
const CLIMATE_LIMIT: f64 = 0.3;
/// Bloques de tierra bajo la superficie antes de la piedra.
const TOPSOIL_DEPTH: i32 = 3;

/// Identificadores de estado de bloque en el registro de 26.3.
pub const GRASS_BLOCK: i32 = 9;
pub const DIRT: i32 = 10;
pub const SAND: i32 = 121;
pub const SNOW_BLOCK: i32 = 8598;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Biome {
    Plains,
    Desert,
    SnowyPlains,
}

impl Biome {
    /// Nombre del bioma en el registro `worldgen/biome`.
    pub fn registry_name(self) -> &'static str {
        match self {
            Biome::Plains => "minecraft:plains",
            Biome::Desert => "minecraft:desert",
            Biome::SnowyPlains => "minecraft:snowy_plains",
        }
    }

    /// Altura máxima del relieve sobre la base, en bloques.
    fn relief(self) -> f64 {
        match self {
            Biome::Plains => 6.0,
            Biome::Desert => 3.0,
            Biome::SnowyPlains => 9.0,
        }
    }

    fn surface(self) -> i32 {
        match self {
            Biome::Plains => GRASS_BLOCK,
            Biome::Desert => SAND,
            Biome::SnowyPlains => SNOW_BLOCK,
        }
    }

    fn subsurface(self) -> i32 {
        match self {
            Biome::Plains | Biome::SnowyPlains => DIRT,
            Biome::Desert => SAND,
        }
    }
}

/// Terreno de una columna: la `y` del bloque más alto que no es aire y su bioma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub height: i32,
    pub biome: Biome,
}

pub fn column(x: i32, z: i32) -> Column {
    let (fx, fz) = (f64::from(x), f64::from(z));
    let climate = fractal(fx, fz, CLIMATE_SCALE, 1);
    let biome = if climate > CLIMATE_LIMIT {
        Biome::Desert
    } else if climate < -CLIMATE_LIMIT {
        Biome::SnowyPlains
    } else {
        Biome::Plains
    };
    let relief = fractal(fx, fz, RELIEF_SCALE, 2);
    let height = BASE_HEIGHT + ((relief + 1.0) * 0.5 * biome.relief()).round() as i32;
    Column { height, biome }
}

/// Estado de un bloque dentro de su columna. Bajo la superficie hay tierra y luego piedra.
/// Por debajo de 63 es el suelo de piedra de siempre.
pub fn block_in_column(column: Column, y: i32) -> i32 {
    if y <= FLOOR_TOP_Y {
        default_block_state(y)
    } else if y > column.height {
        BLOCK_STATE_AIR
    } else if y == column.height {
        column.biome.surface()
    } else if y >= column.height - TOPSOIL_DEPTH {
        column.biome.subsurface()
    } else {
        BLOCK_STATE_STONE
    }
}

/// `y` donde se para un jugador que pisa la columna: encima de su superficie.
pub fn standing_y(column: Column) -> f64 {
    f64::from(column.height + 1)
}

/// Punto de aparición por defecto: encima de la superficie del origen.
pub fn spawn_height() -> i32 {
    column(0, 0).height + 1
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

/// Valor aleatorio de una celda de la rejilla, en [-1, 1], con un mezclador de 64 bits.
fn lattice(x: i32, z: i32, salt: u64) -> f64 {
    let mut h = SEED
        ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ u64::from(x as u32).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ u64::from(z as u32).wrapping_mul(0x1656_67B1_9E37_79F9);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// Tres octavas de ruido de valor, normalizadas a [-1, 1].
fn fractal(x: f64, z: f64, scale: f64, salt: u64) -> f64 {
    let mut total = 0.0;
    let mut weight = 0.0;
    let mut amplitude = 1.0;
    let mut frequency = 1.0;
    for octave in 0..3u64 {
        total += amplitude * value_noise(x * frequency / scale, z * frequency / scale, salt * 8 + octave);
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
    fn heights_stay_above_the_floor_and_inside_the_relief() {
        for x in (-400..400).step_by(37) {
            for z in (-400..400).step_by(41) {
                let column = column(x, z);
                assert!(column.height >= BASE_HEIGHT);
                assert!(column.height <= BASE_HEIGHT + 9, "altura {}", column.height);
            }
        }
    }

    #[test]
    fn the_map_has_more_than_one_biome() {
        let mut seen = std::collections::HashSet::new();
        for x in (-2000..2000).step_by(64) {
            for z in (-2000..2000).step_by(64) {
                seen.insert(column(x, z).biome);
            }
        }
        assert!(seen.len() >= 2, "biomas vistos: {seen:?}");
    }

    #[test]
    fn layers_go_surface_then_topsoil_then_stone_then_air() {
        let plains = Column {
            height: 70,
            biome: Biome::Plains,
        };
        assert_eq!(block_in_column(plains, 70), GRASS_BLOCK);
        assert_eq!(block_in_column(plains, 68), DIRT);
        assert_eq!(block_in_column(plains, 66), BLOCK_STATE_STONE);
        assert_eq!(block_in_column(plains, 71), BLOCK_STATE_AIR);
        assert_eq!(block_in_column(plains, 63), BLOCK_STATE_STONE);
        assert_eq!(block_in_column(plains, -64), BLOCK_STATE_STONE);
    }

    #[test]
    fn the_desert_is_sand_all_the_way_down_to_the_stone() {
        let desert = Column {
            height: 66,
            biome: Biome::Desert,
        };
        assert_eq!(block_in_column(desert, 66), SAND);
        assert_eq!(block_in_column(desert, 64), SAND);
        assert_eq!(block_in_column(desert, 62), BLOCK_STATE_STONE);
    }

    #[test]
    fn the_spawn_point_is_above_the_ground() {
        assert!(spawn_height() > FLOOR_TOP_Y);
        assert_eq!(spawn_height(), column(0, 0).height + 1);
    }
}
