//! Cama y ancla de reaparición: qué hace cada una al usarla y dónde se reaparece.
//!
//! Port de `BedBlock.useWithoutItem`, `RespawnAnchorBlock.useItemOn` /
//! `useWithoutItem` y `ServerPlayer.findRespawnAndUseSpawnBlock`. Lo que depende del
//! mundo se pasa como cierre para que sea puro.

use super::super::{fluid, heightmap, BlockCoord};
use super::Dimension;

/// Primer y último estado de las 16 camas de color (16 estados cada una: orientación
/// norte, sur, oeste, este × ocupada sí/no × cabecera/pies).
const BED_FIRST: i32 = 2_030;
const BED_LAST: i32 = 2_285;
/// `respawn_anchor[charges=0]`; los cuatro siguientes son 1..4 cargas.
pub const ANCHOR_EMPTY: i32 = 25_178;
pub const ANCHOR_MAX_CHARGES: i32 = 4;

/// Punto de reaparición del jugador: la cama o el ancla y su dimensión.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RespawnPoint {
    pub dimension: Dimension,
    pub position: BlockCoord,
}

pub fn is_bed(state: i32) -> bool {
    (BED_FIRST..=BED_LAST).contains(&state)
}

/// La otra mitad de una cama: la cabecera está un bloque hacia donde mira la cama.
pub fn bed_other_half(state: i32, position: BlockCoord) -> Option<BlockCoord> {
    if !is_bed(state) {
        return None;
    }
    let offset = (state - BED_FIRST) % 16;
    let facing = offset / 4;
    let head = offset % 2 == 0;
    let (dx, dz) = match facing {
        0 => (0, -1),
        1 => (0, 1),
        2 => (-1, 0),
        _ => (1, 0),
    };
    Some(if head {
        position.offset((-dx, 0, -dz))
    } else {
        position.offset((dx, 0, dz))
    })
}

/// Cargas de un ancla, o `None` si no es un ancla.
pub fn anchor_charges(state: i32) -> Option<i32> {
    (ANCHOR_EMPTY..=ANCHOR_EMPTY + ANCHOR_MAX_CHARGES)
        .contains(&state)
        .then_some(state - ANCHOR_EMPTY)
}

pub fn anchor_with(charges: i32) -> i32 {
    ANCHOR_EMPTY + charges.clamp(0, ANCHOR_MAX_CHARGES)
}

/// Lo que pasa al usar una cama o un ancla.
#[derive(Debug, Clone, PartialEq)]
pub enum BlockUse {
    /// Fija la reaparición aquí, con el mensaje de vanilla.
    SetSpawn(RespawnPoint),
    /// Explota (la cama fuera del overworld, el ancla fuera del Nether): hay que
    /// quitar estas casillas y hacer la explosión en la primera.
    Explode(Vec<BlockCoord>),
    /// El ancla gana una carga: su nuevo estado.
    Charge(i32),
    /// Nada (un ancla vacía sin piedra luminosa).
    Pass,
}

/// `BedBlock.useWithoutItem`.
pub fn use_bed(dimension: Dimension, state: i32, position: BlockCoord) -> BlockUse {
    let Some(other) = bed_other_half(state, position) else {
        return BlockUse::Pass;
    };
    if !dimension.bed_works() {
        return BlockUse::Explode(vec![position, other]);
    }
    // Como vanilla, la reaparición queda en la cabecera.
    let head = if (state - BED_FIRST) % 2 == 0 {
        position
    } else {
        other
    };
    BlockUse::SetSpawn(RespawnPoint {
        dimension,
        position: head,
    })
}

/// `RespawnAnchorBlock`: con piedra luminosa se carga (si no está llena); sin ella, en el
/// Nether fija la reaparición si tiene carga, y en otra dimensión explota.
pub fn use_anchor(
    dimension: Dimension,
    state: i32,
    position: BlockCoord,
    holding_glowstone: bool,
) -> BlockUse {
    let Some(charges) = anchor_charges(state) else {
        return BlockUse::Pass;
    };
    if holding_glowstone && charges < ANCHOR_MAX_CHARGES {
        return BlockUse::Charge(anchor_with(charges + 1));
    }
    if charges == 0 {
        return BlockUse::Pass;
    }
    if !dimension.respawn_anchor_works() {
        return BlockUse::Explode(vec![position]);
    }
    BlockUse::SetSpawn(RespawnPoint {
        dimension,
        position,
    })
}

/// ¿Puede estar de pie un jugador con los pies en `feet`? Suelo sólido, y dos casillas
/// libres sin fluido.
fn can_stand(get: &impl Fn(BlockCoord) -> i32, feet: BlockCoord) -> bool {
    let free = |state: i32| !heightmap::blocks_motion(state) && !fluid::is_fluid(state);
    heightmap::blocks_motion(get(feet.offset((0, -1, 0))))
        && free(get(feet))
        && free(get(feet.offset((0, 1, 0))))
}

/// Dónde se reaparece junto a una cama o un ancla, o `None` si el bloque ya no está o
/// está tapado. Busca, como `BedBlock.findStandUpPosition` y
/// `RespawnAnchorBlock.findStandUpPosition`, en las casillas de alrededor a la misma
/// altura, una por debajo y una por encima.
pub fn stand_up_position(
    get: &impl Fn(BlockCoord) -> i32,
    point: RespawnPoint,
) -> Option<(f64, f64, f64)> {
    let state = get(point.position);
    let valid = match point.dimension {
        dimension if is_bed(state) => dimension.bed_works(),
        dimension => {
            anchor_charges(state).is_some_and(|charges| charges > 0)
                && dimension.respawn_anchor_works()
        }
    };
    if !valid {
        return None;
    }
    let mut cells = Vec::new();
    for dy in [0, 1, -1] {
        for (dx, dz) in [
            (0, -1),
            (-1, 0),
            (0, 1),
            (1, 0),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ] {
            cells.push(point.position.offset((dx, dy, dz)));
        }
    }
    if let Some(other) = bed_other_half(state, point.position) {
        for dy in [0, 1] {
            for (dx, dz) in [(0, -1), (-1, 0), (0, 1), (1, 0)] {
                cells.push(other.offset((dx, dy, dz)));
            }
        }
    }
    cells.push(point.position.offset((0, 1, 0)));
    cells
        .into_iter()
        .find(|&feet| can_stand(get, feet))
        .map(|feet| {
            (
                f64::from(feet.x) + 0.5,
                f64::from(feet.y),
                f64::from(feet.z) + 0.5,
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::flat_world::BLOCK_STATE_AIR;

    /// `red_bed[facing=north,occupied=false,part=head]` y su pie.
    const RED_HEAD_NORTH: i32 = 2_254 + 2;
    const RED_FOOT_NORTH: i32 = 2_254 + 3;

    #[test]
    fn las_dos_mitades_de_la_cama() {
        let head = BlockCoord::new(0, 64, 0);
        assert_eq!(
            bed_other_half(RED_HEAD_NORTH, head),
            Some(BlockCoord::new(0, 64, 1))
        );
        assert_eq!(
            bed_other_half(RED_FOOT_NORTH, BlockCoord::new(0, 64, 1)),
            Some(head)
        );
        assert_eq!(bed_other_half(1, head), None);
    }

    #[test]
    fn la_cama_fija_la_reaparición_en_el_overworld_y_explota_en_el_nether() {
        let foot = BlockCoord::new(0, 64, 1);
        assert_eq!(
            use_bed(Dimension::Overworld, RED_FOOT_NORTH, foot),
            BlockUse::SetSpawn(RespawnPoint {
                dimension: Dimension::Overworld,
                position: BlockCoord::new(0, 64, 0),
            })
        );
        assert!(
            matches!(use_bed(Dimension::Nether, RED_FOOT_NORTH, foot), BlockUse::Explode(cells) if cells.len() == 2)
        );
        assert!(matches!(
            use_bed(Dimension::End, RED_HEAD_NORTH, foot),
            BlockUse::Explode(_)
        ));
    }

    #[test]
    fn el_ancla_se_carga_y_solo_vale_en_el_nether() {
        let at = BlockCoord::new(0, 40, 0);
        assert_eq!(
            use_anchor(Dimension::Nether, ANCHOR_EMPTY, at, true),
            BlockUse::Charge(ANCHOR_EMPTY + 1)
        );
        assert_eq!(
            use_anchor(Dimension::Nether, ANCHOR_EMPTY, at, false),
            BlockUse::Pass
        );
        assert_eq!(
            use_anchor(Dimension::Nether, anchor_with(4), at, true),
            BlockUse::SetSpawn(RespawnPoint {
                dimension: Dimension::Nether,
                position: at
            })
        );
        assert_eq!(
            use_anchor(Dimension::Overworld, anchor_with(2), at, false),
            BlockUse::Explode(vec![at])
        );
    }

    #[test]
    fn se_reaparece_junto_a_la_cama_si_sigue_ahí() {
        let head = BlockCoord::new(0, 64, 0);
        let get = |p: BlockCoord| {
            if p == head {
                RED_HEAD_NORTH
            } else if p == BlockCoord::new(0, 64, 1) {
                RED_FOOT_NORTH
            } else if p.y <= 63 {
                1
            } else {
                BLOCK_STATE_AIR
            }
        };
        let point = RespawnPoint {
            dimension: Dimension::Overworld,
            position: head,
        };
        let (x, y, z) = stand_up_position(&get, point).expect("sitio");
        assert_eq!(y, 64.0);
        assert!((x - 0.5).abs() <= 1.0 && (z - 0.5).abs() <= 2.0);
        // Sin cama, no vale.
        let gone = |p: BlockCoord| if p.y <= 63 { 1 } else { BLOCK_STATE_AIR };
        assert_eq!(stand_up_position(&gone, point), None);
        // En una cueva (`cave_air` = 18650), la cama sigue sirviendo.
        let cave = |p: BlockCoord| {
            if p == head {
                RED_HEAD_NORTH
            } else if p == BlockCoord::new(0, 64, 1) {
                RED_FOOT_NORTH
            } else if p.y <= 63 {
                1
            } else {
                18_650
            }
        };
        assert!(stand_up_position(&cave, point).is_some());
    }
}
