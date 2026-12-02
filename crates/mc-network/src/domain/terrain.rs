use super::flat_world::{
    default_block_state, BLOCK_STATE_AIR, BLOCK_STATE_STONE, FLOOR_TOP_Y, MIN_Y, WORLD_HEIGHT,
};
use super::fluid;

/// Semilla fija hasta que exista configuración. Con la misma semilla el terreno sale igual,
/// así que no se guarda: solo se guardan los bloques cambiados encima.
const SEED: u64 = 0x5EED_0C0F_FEE1_2026;
/// La superficie de tierra empieza justo encima del mar, que está en 63.
const BASE_HEIGHT: i32 = FLOOR_TOP_Y + 1;
/// Nivel del mar. El agua de océanos y ríos llega hasta aquí.
pub const SEA_LEVEL: i32 = FLOOR_TOP_Y;
/// Por debajo de esta altura, y por encima de la pizarra, el interior es piedra.
/// El suelo de los océanos queda encima, así una sección entera de ese tramo
/// se puede rellenar de piedra de un golpe.
pub const DEEP_STONE_TOP: i32 = 47;
/// Última capa que todavía puede ser bedrock. La de y = -64 es maciza.
pub const BEDROCK_SPIKE_TOP: i32 = MIN_Y + 4;
/// Hasta aquí la pizarra es maciza. Entre esta altura y `DEEPSLATE_FADE_TOP` se mezcla con piedra.
pub const DEEPSLATE_SOLID_TOP: i32 = 0;
/// Por encima de esta altura ya no hay pizarra.
pub const DEEPSLATE_FADE_TOP: i32 = 7;
/// Radio, en bloques, de la llanura de aparición. Ahí nacen el jugador y las criaturas.
const SPAWN_RADIUS: i64 = 64;
/// Hasta esta distancia el mar se levanta hacia la orilla para no abrir un acantilado.
const SHELF_RADIUS: f64 = 220.0;
const RELIEF_SCALE: f64 = 48.0;
/// Escala del clima (temperatura y humedad): zonas de cientos de bloques, no parches.
const CLIMATE_SCALE: f64 = 420.0;
/// Bloques de tierra bajo la superficie antes de la piedra.
const TOPSOIL_DEPTH: i32 = 3;

/// Identificadores de estado de bloque en el registro de 26.3.
/// La hierba con nieve es el estado anterior al por defecto (la nieve es el primer valor).
pub const GRASS_BLOCK: i32 = 9;
pub const GRASS_SNOWY: i32 = 8;
pub const DIRT: i32 = 10;
pub const COARSE_DIRT: i32 = 11;
pub const PODZOL_SNOWY: i32 = 12;
pub const PODZOL: i32 = 13;
pub const SAND: i32 = 121;
pub const RED_SAND: i32 = 126;
pub const GRAVEL: i32 = 127;
pub const MUD: i32 = 33772;
/// Bedrock, un solo estado. Es la capa del fondo del mundo.
pub const BEDROCK: i32 = 88;
/// Pizarra profunda con el eje vertical, el estado por defecto de 26.3.
pub const DEEPSLATE: i32 = 33774;
pub const MYCELIUM: i32 = 10653;
pub const SNOW_BLOCK: i32 = 8598;
pub const ICE: i32 = 8597;

const TERRACOTTA: [i32; 8] = [
    13212, // naranja
    13223, // marrón
    13225, // rojo
    13215, // amarillo
    13211, // blanco
    13219, // gris claro
    14759, // terracota
    13218, // gris
];

/// Biomas del registro `worldgen/biome` de 26.3. Cada uno existe como archivo del cliente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Biome {
    Plains,
    SunflowerPlains,
    Forest,
    FlowerForest,
    BirchForest,
    OldGrowthBirchForest,
    DarkForest,
    PaleGarden,
    CherryGrove,
    Desert,
    Savanna,
    SavannaPlateau,
    WindsweptSavanna,
    Jungle,
    SparseJungle,
    BambooJungle,
    Taiga,
    SnowyTaiga,
    OldGrowthSpruceTaiga,
    OldGrowthPineTaiga,
    SnowyPlains,
    IceSpikes,
    Grove,
    SnowySlopes,
    JaggedPeaks,
    Meadow,
    Swamp,
    MangroveSwamp,
    Badlands,
    ErodedBadlands,
    WoodedBadlands,
    WindsweptHills,
    WindsweptForest,
    WindsweptGravellyHills,
    StonyPeaks,
    MushroomFields,
    Ocean,
    ColdOcean,
    LukewarmOcean,
    WarmOcean,
    FrozenOcean,
    DeepOcean,
    DeepColdOcean,
    DeepLukewarmOcean,
    DeepFrozenOcean,
    River,
    FrozenRiver,
    Beach,
    SnowyBeach,
    StonyShore,
}

impl Biome {
    pub const ALL: [Biome; 50] = [
        Biome::Plains,
        Biome::SunflowerPlains,
        Biome::Forest,
        Biome::FlowerForest,
        Biome::BirchForest,
        Biome::OldGrowthBirchForest,
        Biome::DarkForest,
        Biome::PaleGarden,
        Biome::CherryGrove,
        Biome::Desert,
        Biome::Savanna,
        Biome::SavannaPlateau,
        Biome::WindsweptSavanna,
        Biome::Jungle,
        Biome::SparseJungle,
        Biome::BambooJungle,
        Biome::Taiga,
        Biome::SnowyTaiga,
        Biome::OldGrowthSpruceTaiga,
        Biome::OldGrowthPineTaiga,
        Biome::SnowyPlains,
        Biome::IceSpikes,
        Biome::Grove,
        Biome::SnowySlopes,
        Biome::JaggedPeaks,
        Biome::Meadow,
        Biome::Swamp,
        Biome::MangroveSwamp,
        Biome::Badlands,
        Biome::ErodedBadlands,
        Biome::WoodedBadlands,
        Biome::WindsweptHills,
        Biome::WindsweptForest,
        Biome::WindsweptGravellyHills,
        Biome::StonyPeaks,
        Biome::MushroomFields,
        Biome::Ocean,
        Biome::ColdOcean,
        Biome::LukewarmOcean,
        Biome::WarmOcean,
        Biome::FrozenOcean,
        Biome::DeepOcean,
        Biome::DeepColdOcean,
        Biome::DeepLukewarmOcean,
        Biome::DeepFrozenOcean,
        Biome::River,
        Biome::FrozenRiver,
        Biome::Beach,
        Biome::SnowyBeach,
        Biome::StonyShore,
    ];

    /// Nombre del bioma en el registro `worldgen/biome`.
    pub fn registry_name(self) -> &'static str {
        match self {
            Biome::Plains => "minecraft:plains",
            Biome::SunflowerPlains => "minecraft:sunflower_plains",
            Biome::Forest => "minecraft:forest",
            Biome::FlowerForest => "minecraft:flower_forest",
            Biome::BirchForest => "minecraft:birch_forest",
            Biome::OldGrowthBirchForest => "minecraft:old_growth_birch_forest",
            Biome::DarkForest => "minecraft:dark_forest",
            Biome::PaleGarden => "minecraft:pale_garden",
            Biome::CherryGrove => "minecraft:cherry_grove",
            Biome::Desert => "minecraft:desert",
            Biome::Savanna => "minecraft:savanna",
            Biome::SavannaPlateau => "minecraft:savanna_plateau",
            Biome::WindsweptSavanna => "minecraft:windswept_savanna",
            Biome::Jungle => "minecraft:jungle",
            Biome::SparseJungle => "minecraft:sparse_jungle",
            Biome::BambooJungle => "minecraft:bamboo_jungle",
            Biome::Taiga => "minecraft:taiga",
            Biome::SnowyTaiga => "minecraft:snowy_taiga",
            Biome::OldGrowthSpruceTaiga => "minecraft:old_growth_spruce_taiga",
            Biome::OldGrowthPineTaiga => "minecraft:old_growth_pine_taiga",
            Biome::SnowyPlains => "minecraft:snowy_plains",
            Biome::IceSpikes => "minecraft:ice_spikes",
            Biome::Grove => "minecraft:grove",
            Biome::SnowySlopes => "minecraft:snowy_slopes",
            Biome::JaggedPeaks => "minecraft:jagged_peaks",
            Biome::Meadow => "minecraft:meadow",
            Biome::Swamp => "minecraft:swamp",
            Biome::MangroveSwamp => "minecraft:mangrove_swamp",
            Biome::Badlands => "minecraft:badlands",
            Biome::ErodedBadlands => "minecraft:eroded_badlands",
            Biome::WoodedBadlands => "minecraft:wooded_badlands",
            Biome::WindsweptHills => "minecraft:windswept_hills",
            Biome::WindsweptForest => "minecraft:windswept_forest",
            Biome::WindsweptGravellyHills => "minecraft:windswept_gravelly_hills",
            Biome::StonyPeaks => "minecraft:stony_peaks",
            Biome::MushroomFields => "minecraft:mushroom_fields",
            Biome::Ocean => "minecraft:ocean",
            Biome::ColdOcean => "minecraft:cold_ocean",
            Biome::LukewarmOcean => "minecraft:lukewarm_ocean",
            Biome::WarmOcean => "minecraft:warm_ocean",
            Biome::FrozenOcean => "minecraft:frozen_ocean",
            Biome::DeepOcean => "minecraft:deep_ocean",
            Biome::DeepColdOcean => "minecraft:deep_cold_ocean",
            Biome::DeepLukewarmOcean => "minecraft:deep_lukewarm_ocean",
            Biome::DeepFrozenOcean => "minecraft:deep_frozen_ocean",
            Biome::River => "minecraft:river",
            Biome::FrozenRiver => "minecraft:frozen_river",
            Biome::Beach => "minecraft:beach",
            Biome::SnowyBeach => "minecraft:snowy_beach",
            Biome::StonyShore => "minecraft:stony_shore",
        }
    }

    /// El bioma del registro `worldgen/biome` con este nombre, o `None` si no está
    /// en la lista del overworld de este port.
    pub fn from_registry_name(name: &str) -> Option<Biome> {
        Self::ALL
            .into_iter()
            .find(|biome| biome.registry_name() == name)
    }

    /// Océano o río: el agua llega al nivel del mar y el fondo puede quedar por debajo.
    pub fn oceanic(self) -> bool {
        matches!(
            self,
            Biome::Ocean
                | Biome::ColdOcean
                | Biome::LukewarmOcean
                | Biome::WarmOcean
                | Biome::FrozenOcean
                | Biome::DeepOcean
                | Biome::DeepColdOcean
                | Biome::DeepLukewarmOcean
                | Biome::DeepFrozenOcean
                | Biome::River
                | Biome::FrozenRiver
        )
    }

    /// Hay agua desde el suelo hasta el nivel del mar.
    pub fn submerged(self) -> bool {
        self.oceanic() || matches!(self, Biome::Swamp | Biome::MangroveSwamp)
    }

    /// Capa de hielo en la superficie del agua.
    pub fn icy_cap(self) -> bool {
        matches!(
            self,
            Biome::FrozenOcean | Biome::DeepFrozenOcean | Biome::FrozenRiver
        )
    }

    /// Capa de nieve encima de la superficie.
    pub fn snowy(self) -> bool {
        matches!(
            self,
            Biome::SnowyPlains
                | Biome::SnowyTaiga
                | Biome::SnowyBeach
                | Biome::SnowySlopes
                | Biome::Grove
                | Biome::IceSpikes
                | Biome::JaggedPeaks
        )
    }

    /// Hierba donde pueden aparecer criaturas, si el bloque de encima está libre.
    pub fn grassy(self) -> bool {
        matches!(
            self,
            Biome::Plains
                | Biome::SunflowerPlains
                | Biome::Forest
                | Biome::FlowerForest
                | Biome::BirchForest
                | Biome::OldGrowthBirchForest
                | Biome::DarkForest
                | Biome::PaleGarden
                | Biome::CherryGrove
                | Biome::Jungle
                | Biome::SparseJungle
                | Biome::BambooJungle
                | Biome::Savanna
                | Biome::WindsweptSavanna
                | Biome::Meadow
                | Biome::Swamp
                | Biome::WindsweptForest
        )
    }

    fn deep(self) -> bool {
        matches!(
            self,
            Biome::DeepOcean
                | Biome::DeepColdOcean
                | Biome::DeepLukewarmOcean
                | Biome::DeepFrozenOcean
        )
    }

    fn badlands(self) -> bool {
        matches!(
            self,
            Biome::Badlands | Biome::ErodedBadlands | Biome::WoodedBadlands
        )
    }

    /// Bloque de la superficie. La nieve, los árboles y las flores van encima.
    fn surface(self) -> i32 {
        match self {
            Biome::SnowyPlains | Biome::IceSpikes | Biome::Grove | Biome::SnowySlopes => {
                GRASS_SNOWY
            }
            Biome::SnowyTaiga => PODZOL_SNOWY,
            Biome::Taiga | Biome::OldGrowthSpruceTaiga | Biome::OldGrowthPineTaiga => PODZOL,
            Biome::Desert
            | Biome::Beach
            | Biome::SnowyBeach
            | Biome::WarmOcean
            | Biome::LukewarmOcean => SAND,
            Biome::Ocean
            | Biome::ColdOcean
            | Biome::FrozenOcean
            | Biome::River
            | Biome::DeepOcean
            | Biome::DeepColdOcean
            | Biome::DeepFrozenOcean => GRAVEL,
            Biome::DeepLukewarmOcean => SAND,
            Biome::FrozenRiver => DIRT,
            Biome::MangroveSwamp => MUD,
            Biome::MushroomFields => MYCELIUM,
            Biome::WoodedBadlands => COARSE_DIRT,
            Biome::Badlands | Biome::ErodedBadlands => RED_SAND,
            Biome::WindsweptGravellyHills => GRAVEL,
            Biome::WindsweptHills | Biome::StonyPeaks | Biome::JaggedPeaks | Biome::StonyShore => {
                BLOCK_STATE_STONE
            }
            _ => GRASS_BLOCK,
        }
    }

    /// Relleno bajo la superficie, antes de la piedra.
    fn soil(self) -> i32 {
        match self {
            Biome::Desert
            | Biome::Beach
            | Biome::SnowyBeach
            | Biome::WarmOcean
            | Biome::LukewarmOcean
            | Biome::DeepLukewarmOcean => SAND,
            Biome::Ocean
            | Biome::ColdOcean
            | Biome::FrozenOcean
            | Biome::River
            | Biome::DeepOcean
            | Biome::DeepColdOcean
            | Biome::DeepFrozenOcean
            | Biome::WindsweptGravellyHills => GRAVEL,
            Biome::MangroveSwamp => MUD,
            Biome::WindsweptHills | Biome::StonyPeaks | Biome::JaggedPeaks | Biome::StonyShore => {
                BLOCK_STATE_STONE
            }
            _ => DIRT,
        }
    }
}

/// Terreno de una columna: la `y` del bloque sólido más alto, su bioma y hasta
/// dónde llega lo que tapa el cielo (agua, y luego árboles al decorar el chunk).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub height: i32,
    pub biome: Biome,
    pub sky_top: i32,
}

impl Column {
    pub fn new(height: i32, biome: Biome) -> Self {
        let sky_top = if biome.submerged() && height < SEA_LEVEL {
            SEA_LEVEL
        } else {
            height
        };
        Self {
            height,
            biome,
            sky_top,
        }
    }
}

pub fn column(x: i32, z: i32) -> Column {
    let away = dist2(x, z);
    let biome = if away <= SPAWN_RADIUS * SPAWN_RADIUS {
        Biome::Plains
    } else {
        pick_biome(x, z)
    };
    let mut height = raw_height(biome, x, z);
    height = raise_shelf(height, away);
    let mut biome = biome;
    // Un océano levantado hasta la orilla es playa: arena, sin un hoyo de agua.
    if biome.oceanic() && height >= SEA_LEVEL - 1 {
        let temperature = sample(x, z, 240.0, 4);
        biome = if temperature < -0.25 {
            Biome::SnowyBeach
        } else {
            Biome::Beach
        };
    }
    Column::new(height, biome)
}
include!("terrain/block_in_column_to_neighbouring_columns_never_jump.rs");
