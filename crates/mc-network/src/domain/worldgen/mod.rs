//! Decoración del terreno generado: la etapa `features` de vanilla.
//!
//! El generador de ruido (`vanilla_chunk`, `dimensions::noise_gen`) deja la piedra, el
//! agua y la superficie; esto añade lo que vanilla pone después leyendo el data pack:
//! menas, árboles, pasto, flores, lagos, manantiales, geodas, mazmorras, hielo y nieve.
//!
//! ```text
//! random.rs     WorldgenRandom (bits de Xoroshiro con el algoritmo de java.util.Random)
//! blocks.rs     estados ↔ bloques y propiedades, tags de bloque
//! region.rs     los 3×3 chunks donde se decora el del centro
//! model.rs      proveedores, predicados, pruebas de regla y modificadores de colocación
//! features.rs   las características y `FeaturePlacer`
//! features_place.rs  menas, lagos, geodas y el resto de la colocación básica
//! features_end.rs    islas, coral, pilares y puerta del End
//! trees.rs      árboles (troncos, copas y decoradores)
//! library.rs    carga del data pack (características y biomas)
//! decorator.rs  orden de vanilla por paso y decoración de un chunk
//! noise.rs      ruido suave que sustituye a los ruidos "legacy" de vanilla
//! ```

pub mod aquifer;
pub mod blocks;
pub mod decorator;
pub mod end_city;
pub mod features;
pub mod features_end;
pub mod features_extra;
pub mod features_place;
pub mod library;
pub mod model;
pub mod noise;
pub mod random;
pub mod region;
pub mod template;
pub mod trees;

pub use decorator::{shared_decorator, Decorator};
pub use region::Region;

#[cfg(test)]
pub(crate) mod tests {
    /// La carpeta de datos del juego, o `None` si no hay ninguna (los tests se saltan).
    pub(crate) fn data_root() -> Option<std::path::PathBuf> {
        crate::adapters::data_pack::game_data_dir()
    }
}
