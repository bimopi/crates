//! La zona de 3×3 chunks donde se decora el del centro (`WorldGenRegion` de vanilla).
//!
//! Vanilla deja que las características de un chunk escriban en sus ocho vecinos (un
//! árbol en el borde) y que lean más lejos; aquí se lee y se escribe solo dentro de los
//! 3×3, que es el radio de escritura de vanilla (`ensureCanWrite`). Los bloques van en
//! los arrays del terreno (`u16`, orden `y_local·256 + z·16 + x`).

use super::super::flat_world::{MIN_Y, WORLD_HEIGHT};
use super::super::heightmap;

/// Tipos de `Heightmap.Types` que usan las características.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeightmapKind {
    WorldSurfaceWg,
    WorldSurface,
    OceanFloorWg,
    OceanFloor,
    MotionBlocking,
    MotionBlockingNoLeaves,
}

impl HeightmapKind {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "WORLD_SURFACE_WG" => Self::WorldSurfaceWg,
            "WORLD_SURFACE" => Self::WorldSurface,
            "OCEAN_FLOOR_WG" => Self::OceanFloorWg,
            "OCEAN_FLOOR" => Self::OceanFloor,
            "MOTION_BLOCKING" => Self::MotionBlocking,
            "MOTION_BLOCKING_NO_LEAVES" => Self::MotionBlockingNoLeaves,
            _ => return None,
        })
    }

    fn counts(self, state: i32) -> bool {
        match self {
            Self::WorldSurfaceWg | Self::WorldSurface => !heightmap::is_air(state),
            Self::OceanFloorWg | Self::OceanFloor => heightmap::blocks_motion(state),
            Self::MotionBlocking => heightmap::is_motion_blocking(state),
            Self::MotionBlockingNoLeaves => heightmap::is_motion_blocking_no_leaves(state),
        }
    }
}

/// Los 3×3 chunks alrededor del que se decora.
pub struct Region<'a> {
    center: (i32, i32),
    /// Índice `(dz + 1)·3 + (dx + 1)`.
    blocks: [Option<&'a mut [u16]>; 9],
    biomes: [Option<&'a [String; 16]>; 9],
    touched: [bool; 9],
    /// Altura mínima y número de bloques de la dimensión (`isOutsideBuildHeight`).
    min_y: i32,
    height: i32,
    pub loot_chests: Vec<(super::super::block_coord::BlockCoord, &'static str, i64)>,
    pub sentry_shulkers: Vec<super::super::block_coord::BlockCoord>,
    pub elytra_frames: Vec<(super::super::block_coord::BlockCoord, u8)>,
}

impl<'a> Region<'a> {
    pub fn new(center: (i32, i32), min_y: i32, height: i32) -> Self {
        Self {
            center,
            blocks: std::array::from_fn(|_| None),
            biomes: [None; 9],
            touched: [false; 9],
            min_y: min_y.max(MIN_Y),
            height: height.min(WORLD_HEIGHT as i32 - (min_y.max(MIN_Y) - MIN_Y)),
            loot_chests: Vec::new(),
            sentry_shulkers: Vec::new(),
            elytra_frames: Vec::new(),
        }
    }

    /// Engancha el terreno de un chunk de la zona.
    pub fn attach(&mut self, chunk: (i32, i32), blocks: &'a mut [u16], biomes: &'a [String; 16]) {
        if let Some(slot) = self.slot_of_chunk(chunk) {
            self.blocks[slot] = Some(blocks);
            self.biomes[slot] = Some(biomes);
        }
    }

    pub fn center(&self) -> (i32, i32) {
        self.center
    }

    pub fn min_y(&self) -> i32 {
        self.min_y
    }

    /// Primera `y` por encima de la dimensión (`getMaxY() + 1`).
    pub fn top_y(&self) -> i32 {
        self.min_y + self.height
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// `isOutsideBuildHeight`.
    pub fn outside_build_height(&self, y: i32) -> bool {
        y < self.min_y || y >= self.top_y()
    }

    /// Chunks de la zona en los que se escribió algo.
    pub fn touched_chunks(&self) -> Vec<(i32, i32)> {
        (0..9)
            .filter(|&slot| self.touched[slot])
            .map(|slot| {
                (
                    self.center.0 + (slot % 3) as i32 - 1,
                    self.center.1 + (slot / 3) as i32 - 1,
                )
            })
            .collect()
    }

    fn slot_of_chunk(&self, chunk: (i32, i32)) -> Option<usize> {
        let dx = chunk.0 - self.center.0;
        let dz = chunk.1 - self.center.1;
        ((-1..=1).contains(&dx) && (-1..=1).contains(&dz)).then(|| ((dz + 1) * 3 + dx + 1) as usize)
    }

    fn locate(&self, x: i32, y: i32, z: i32) -> Option<(usize, usize)> {
        if !(MIN_Y..MIN_Y + WORLD_HEIGHT as i32).contains(&y) {
            return None;
        }
        let slot = self.slot_of_chunk((x.div_euclid(16), z.div_euclid(16)))?;
        let index =
            (y - MIN_Y) as usize * 256 + z.rem_euclid(16) as usize * 16 + x.rem_euclid(16) as usize;
        Some((slot, index))
    }

    /// Estado de un bloque. Fuera de la zona o del mundo, aire.
    pub fn get(&self, x: i32, y: i32, z: i32) -> i32 {
        match self.locate(x, y, z) {
            Some((slot, index)) => self.blocks[slot]
                .as_ref()
                .map_or(0, |blocks| i32::from(blocks[index])),
            None => 0,
        }
    }

    /// ¿Se puede escribir aquí? Dentro de los 3×3 y de la altura de la dimensión.
    pub fn can_write(&self, x: i32, y: i32, z: i32) -> bool {
        !self.outside_build_height(y)
            && self
                .locate(x, y, z)
                .is_some_and(|(slot, _)| self.blocks[slot].is_some())
    }

    /// Escribe un bloque si cae en la zona. Devuelve si se escribió.
    pub fn set(&mut self, x: i32, y: i32, z: i32, state: i32) -> bool {
        if self.outside_build_height(y) {
            return false;
        }
        let Some((slot, index)) = self.locate(x, y, z) else {
            return false;
        };
        let Some(blocks) = self.blocks[slot].as_mut() else {
            return false;
        };
        let state = state.clamp(0, i32::from(u16::MAX)) as u16;
        if blocks[index] != state {
            blocks[index] = state;
            self.touched[slot] = true;
        }
        true
    }

    /// Altura de un mapa en una columna: la `y` del bloque más alto que cuenta, más uno,
    /// o la mínima de la dimensión si no hay ninguno.
    pub fn height_at(&self, kind: HeightmapKind, x: i32, z: i32) -> i32 {
        let Some((slot, _)) = self.locate(x, MIN_Y, z) else {
            return self.min_y;
        };
        let Some(blocks) = self.blocks[slot].as_ref() else {
            return self.min_y;
        };
        let column = z.rem_euclid(16) as usize * 16 + x.rem_euclid(16) as usize;
        let top = (self.top_y() - MIN_Y) as usize;
        let bottom = (self.min_y - MIN_Y) as usize;
        for local_y in (bottom..top).rev() {
            if kind.counts(i32::from(blocks[local_y * 256 + column])) {
                return MIN_Y + local_y as i32 + 1;
            }
        }
        self.min_y
    }

    /// Bioma de una posición: el de su celda de 4×4 (los biomas del chunk no cambian con
    /// la altura en este servidor).
    pub fn biome(&self, x: i32, z: i32) -> &str {
        let Some(slot) = self.slot_of_chunk((x.div_euclid(16), z.div_euclid(16))) else {
            return "minecraft:plains";
        };
        let Some(biomes) = self.biomes[slot] else {
            return "minecraft:plains";
        };
        let cell = (z.rem_euclid(16) / 4 * 4 + x.rem_euclid(16) / 4) as usize;
        &biomes[cell]
    }

    /// Todos los biomas de los chunks de la zona (los `possibleBiomes` de vanilla).
    pub fn biomes_present(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for biomes in self.biomes.iter().flatten() {
            for biome in biomes.iter() {
                if !out.contains(&biome.as_str()) {
                    out.push(biome);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_escribe_y_mide_alturas_dentro_de_la_zona() {
        let mut arrays: Vec<Vec<u16>> = (0..9).map(|_| vec![0u16; WORLD_HEIGHT * 256]).collect();
        let biomes: [String; 16] = std::array::from_fn(|_| "minecraft:forest".to_owned());
        let mut region = Region::new((0, 0), MIN_Y, WORLD_HEIGHT as i32);
        for (slot, array) in arrays.iter_mut().enumerate() {
            let chunk = ((slot % 3) as i32 - 1, (slot / 3) as i32 - 1);
            region.attach(chunk, array, &biomes);
        }
        assert!(region.set(-1, 60, 20, 1), "el vecino se puede escribir");
        assert!(!region.set(40, 60, 0, 1), "a dos chunks no");
        assert_eq!(region.get(-1, 60, 20), 1);
        assert_eq!(region.height_at(HeightmapKind::WorldSurfaceWg, -1, 20), 61);
        assert_eq!(region.height_at(HeightmapKind::WorldSurfaceWg, 5, 5), MIN_Y);
        assert_eq!(region.touched_chunks(), vec![(-1, 1)]);
        assert_eq!(region.biome(3, 3), "minecraft:forest");
    }
}
