//! El generador de chunks de cada dimensión, detrás de un solo tipo.
//!
//! La sesión guarda una lista de generadores y no necesita saber cuál es: el overworld
//! usa `VanillaChunkGen` y el Nether y el End el generador de ruido genérico.

use std::path::Path;

use super::super::vanilla_chunk::{GeneratedChunk, VanillaChunkGen};
use super::noise_gen::NoiseDimensionGen;
use super::Dimension;

/// Generador de una dimensión.
pub enum DimensionGen {
    Overworld(Box<VanillaChunkGen>),
    Noise(Box<NoiseDimensionGen>),
}

impl DimensionGen {
    /// Crea el generador que corresponde a la dimensión.
    pub fn new(data_root: &Path, seed: i64, dimension: Dimension) -> Result<Self, String> {
        Ok(match dimension {
            Dimension::Overworld => {
                Self::Overworld(Box::new(VanillaChunkGen::new(data_root, seed)?))
            }
            other => Self::Noise(Box::new(NoiseDimensionGen::new(data_root, seed, other)?)),
        })
    }

    pub fn dimension(&self) -> Dimension {
        match self {
            Self::Overworld(_) => Dimension::Overworld,
            Self::Noise(generator) => generator.dimension(),
        }
    }

    pub fn generate(&mut self, chunk_x: i32, chunk_z: i32) -> Result<GeneratedChunk, String> {
        match self {
            Self::Overworld(generator) => generator.generate(chunk_x, chunk_z),
            Self::Noise(generator) => generator.generate(chunk_x, chunk_z),
        }
    }

    pub fn clear_caches(&self) {
        match self {
            Self::Overworld(generator) => generator.clear_caches(),
            Self::Noise(generator) => generator.clear_caches(),
        }
    }
}
