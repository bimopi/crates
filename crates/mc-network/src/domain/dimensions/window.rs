//! La ventana vertical que ve el cliente de cada dimensión.
//!
//! El servidor guarda todos los chunks con 24 secciones, de -64 a 319. El cliente del
//! Nether y del End espera 16, de 0 a 255 (su `dimension_type`), así que los bloques
//! y la luz se recortan al mandarlos. Los mapas de altura salen bien solos: se calculan
//! sobre las secciones recortadas y son relativos a su primera `y`.

use super::super::flat_world::{MIN_Y, SECTION_COUNT};
use super::super::light::ChunkLight;
use super::Dimension;

const SECTION_CELLS: usize = 4096;

/// Primera sección guardada que ve el cliente y cuántas ve.
pub fn sections(dimension: Dimension) -> (usize, usize) {
    let first = ((dimension.min_y() - MIN_Y) / 16) as usize;
    let count = (dimension.height() / 16) as usize;
    (first, count.min(SECTION_COUNT - first))
}

/// Los estados de bloque que ve el cliente (en el orden del paquete).
pub fn clip_states(dimension: Dimension, mut states: Vec<i32>) -> Vec<i32> {
    let (first, count) = sections(dimension);
    if first == 0 && count == SECTION_COUNT {
        return states;
    }
    states.truncate((first + count) * SECTION_CELLS);
    states.drain(..first * SECTION_CELLS);
    states
}

/// La luz que ve el cliente: una sección más por arriba y por abajo que los bloques.
/// Sin luz de cielo (Nether), el cielo va vacío.
pub fn clip_light(dimension: Dimension, mut light: ChunkLight) -> ChunkLight {
    let (first, count) = sections(dimension);
    if first != 0 || count != SECTION_COUNT {
        let clip = |sections: &mut Vec<[u8; 2048]>| {
            sections.truncate((first + count + 2).min(sections.len()));
            sections.drain(..first.min(sections.len()));
        };
        clip(&mut light.sky);
        clip(&mut light.block);
    }
    if !dimension.has_skylight() {
        for section in &mut light.sky {
            section.fill(0);
        }
    }
    light
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_nether_ve_de_cero_a_doscientos_cincuenta_y_cinco() {
        assert_eq!(sections(Dimension::Overworld), (0, 24));
        assert_eq!(sections(Dimension::Nether), (4, 16));
        let states: Vec<i32> = (0..24 * 4096).map(|index| index / 4096).collect();
        let clipped = clip_states(Dimension::Nether, states.clone());
        assert_eq!(clipped.len(), 16 * 4096);
        // La primera sección del cliente es la de y = 0 (la quinta guardada).
        assert_eq!(clipped[0], 4);
        assert_eq!(clipped[clipped.len() - 1], 19);
        assert_eq!(clip_states(Dimension::Overworld, states.clone()), states);
    }

    #[test]
    fn la_luz_se_recorta_con_su_sección_de_margen() {
        let light = ChunkLight {
            sky: (0..26).map(|index| [index as u8; 2048]).collect(),
            block: (0..26).map(|index| [index as u8; 2048]).collect(),
        };
        let nether = clip_light(Dimension::Nether, light.clone());
        assert_eq!(nether.block.len(), 18);
        assert_eq!(nether.block[0][0], 4);
        assert!(nether
            .sky
            .iter()
            .all(|section| section.iter().all(|&byte| byte == 0)));
        let end = clip_light(Dimension::End, light);
        assert_eq!(end.sky[1][0], 5);
    }
}
