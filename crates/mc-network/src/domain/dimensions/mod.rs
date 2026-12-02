//! Las tres dimensiones de vanilla: overworld, Nether y End.
//!
//! Cada dimensión es un `WorldState` aparte con su generador. Aquí están los datos
//! fijos de cada una (`dimension_type` y `noise_settings` de 26.3) y las piezas que
//! solo existen fuera del overworld: el generador de ruido genérico, las islas del
//! End, los portales y los puntos de reaparición.
//!
//! El mundo se guarda siempre con 24 secciones (de -64 a 319). El Nether y el End
//! miden 256 bloques desde y = 0 (`min_y` 0, `height` 256 en su `dimension_type`):
//! sus bloques viven en sus coordenadas reales, por debajo de 0 queda aire, y al
//! mandar un chunk se recortan las 16 secciones que el cliente espera (`window`).

pub mod end_fight;
pub mod end_islands;
pub mod end_portal;
pub mod generator;
pub mod nether_portal;
pub mod noise_gen;
pub mod respawn;
pub mod window;

use super::flat_world::MIN_Y;

/// Una dimensión del servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Dimension {
    #[default]
    Overworld,
    Nether,
    End,
}

impl Dimension {
    /// Las tres, en el orden de la lista de dimensiones del paquete de entrada.
    pub const ALL: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];

    /// Posición en `ALL`: el índice de su mundo y su difusor.
    pub fn index(self) -> usize {
        match self {
            Dimension::Overworld => 0,
            Dimension::Nether => 1,
            Dimension::End => 2,
        }
    }

    /// Nombre del nivel (`ResourceKey<Level>`), el que viaja en los paquetes.
    pub fn key(self) -> &'static str {
        match self {
            Dimension::Overworld => "minecraft:overworld",
            Dimension::Nether => "minecraft:the_nether",
            Dimension::End => "minecraft:the_end",
        }
    }

    /// Entrada del registro `dimension_type`.
    pub fn dimension_type(self) -> &'static str {
        self.key()
    }

    /// La dimensión de un nombre de nivel. Sin espacio de nombres también vale.
    pub fn from_key(key: &str) -> Option<Self> {
        let key = key.strip_prefix("minecraft:").unwrap_or(key);
        match key {
            "overworld" => Some(Dimension::Overworld),
            "the_nether" => Some(Dimension::Nether),
            "the_end" => Some(Dimension::End),
            _ => None,
        }
    }

    /// Ajuste de ruido (`worldgen/noise_settings`) y regla de superficie.
    pub fn noise_settings(self) -> &'static str {
        match self {
            Dimension::Overworld => "overworld",
            Dimension::Nether => "nether",
            Dimension::End => "end",
        }
    }

    /// `coordinate_scale` del `dimension_type`: un bloque del Nether son ocho.
    pub fn coordinate_scale(self) -> f64 {
        match self {
            Dimension::Nether => 8.0,
            _ => 1.0,
        }
    }

    /// `min_y` del `dimension_type`: la primera `y` que ve el cliente.
    pub fn min_y(self) -> i32 {
        match self {
            Dimension::Overworld => MIN_Y,
            _ => 0,
        }
    }

    /// `height` del `dimension_type`.
    pub fn height(self) -> i32 {
        match self {
            Dimension::Overworld => 384,
            _ => 256,
        }
    }

    /// `logical_height`: la altura a la que llegan los portales y el techo del Nether.
    pub fn logical_height(self) -> i32 {
        match self {
            Dimension::Overworld => 384,
            Dimension::Nether => 128,
            Dimension::End => 256,
        }
    }

    /// `sea_level` del ajuste de ruido.
    pub fn sea_level(self) -> i32 {
        match self {
            Dimension::Overworld => 63,
            Dimension::Nether => 32,
            Dimension::End => 0,
        }
    }

    /// `has_skylight`: el Nether no tiene luz de cielo.
    pub fn has_skylight(self) -> bool {
        self != Dimension::Nether
    }

    /// `has_fixed_time`: en el Nether y el End el cielo no avanza.
    pub fn has_fixed_time(self) -> bool {
        self != Dimension::Overworld
    }

    /// Solo el overworld tiene clima que se vea (los biomas del Nether y del End no
    /// tienen precipitación).
    pub fn has_weather(self) -> bool {
        self == Dimension::Overworld
    }

    /// `bed_rule.can_set_spawn`: la cama solo fija la reaparición en el overworld; en
    /// las otras explota (`destroy_on_use`).
    pub fn bed_works(self) -> bool {
        self == Dimension::Overworld
    }

    /// `respawn_anchor_works`: solo en el Nether.
    pub fn respawn_anchor_works(self) -> bool {
        self == Dimension::Nether
    }

    /// Carpeta de la dimensión dentro del mundo, como vanilla: el overworld en la raíz.
    pub fn folder(self) -> &'static str {
        match self {
            Dimension::Overworld => "",
            Dimension::Nether => "DIM-1",
            Dimension::End => "DIM1",
        }
    }

    /// Biomas posibles en el orden de `BiomeSource.possibleBiomes()`. Es la lista con
    /// la que vanilla ordena las features de decoración (`FeatureSorter`). El overworld
    /// va en el orden de primera aparición de `biome_parameters/overworld.json`, que se
    /// lee del data pack (`None` aquí).
    pub fn fixed_possible_biomes(self) -> Option<&'static [&'static str]> {
        match self {
            Dimension::Overworld => None,
            Dimension::Nether => Some(&noise_gen::NETHER_BIOMES),
            Dimension::End => Some(&end_islands::END_BIOMES),
        }
    }
}

/// Coordenada horizontal de destino al cruzar de `from` a `to`: se multiplica por el
/// cociente de escalas (`DimensionType.getTeleportationScale`).
pub fn scaled_coordinate(value: f64, from: Dimension, to: Dimension) -> f64 {
    value * from.coordinate_scale() / to.coordinate_scale()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_nombres_van_y_vuelven() {
        for dimension in Dimension::ALL {
            assert_eq!(Dimension::from_key(dimension.key()), Some(dimension));
            assert_eq!(Dimension::ALL[dimension.index()], dimension);
        }
        assert_eq!(Dimension::from_key("the_end"), Some(Dimension::End));
        assert_eq!(Dimension::from_key("minecraft:moon"), None);
    }

    #[test]
    fn el_nether_divide_entre_ocho() {
        assert_eq!(
            scaled_coordinate(800.0, Dimension::Overworld, Dimension::Nether),
            100.0
        );
        assert_eq!(
            scaled_coordinate(-12.5, Dimension::Nether, Dimension::Overworld),
            -100.0
        );
        assert_eq!(
            scaled_coordinate(40.0, Dimension::Overworld, Dimension::End),
            40.0
        );
    }

    #[test]
    fn alturas_de_dimension_type() {
        assert_eq!(Dimension::Overworld.min_y(), -64);
        assert_eq!(Dimension::Nether.min_y() + Dimension::Nether.height(), 256);
        assert_eq!(Dimension::Nether.logical_height(), 128);
        assert!(!Dimension::Nether.has_skylight());
        assert!(Dimension::End.has_fixed_time());
    }
}
