//! El portal del End: el anillo de doce marcos con ojo (`EndPortalFrameBlock`) y la
//! plataforma de obsidiana de llegada (`EndPlatformFeature`).

use super::super::flat_world::BLOCK_STATE_AIR;
use super::super::BlockCoord;
use super::nether_portal::OBSIDIAN;
use crate::domain::block_state;

/// `end_portal_frame[eye=true,facing=north]`; los cuatro siguientes con ojo van sur,
/// oeste y este, y luego los mismos sin ojo.
const FRAME_FIRST: i32 = 11_203;
const FRAME_LAST: i32 = 11_210;
pub const END_PORTAL: i32 = 11_202;
/// El objeto ojo de ender.
pub const ENDER_EYE_ITEM: i32 = crate::domain::item_ids::ENDER_EYE;

/// `ServerLevel.END_SPAWN_POINT`: el jugador aparece aquí y la plataforma va debajo.
pub const END_SPAWN: BlockCoord = BlockCoord {
    x: 100,
    y: 50,
    z: 0,
};
/// `Direction.WEST.toYRot()`: al llegar al End se mira al oeste, hacia la isla.
pub const END_SPAWN_YAW: f32 = 90.0;

pub const BEDROCK: i32 = 88;

/// Fuente central (`EndPodiumFeature`): plataforma de roca madre, borde de piedra del
/// End debajo, aire hasta +32 y cuatro antorchas en la columna central. El interior
/// permanece vacío hasta que se active la salida.
pub fn exit_fountain(center: BlockCoord, active: bool) -> Vec<(BlockCoord, i32)> {
    let end_stone = block_state::default_state("end_stone");
    let wall_torch = block_state::default_state("wall_torch");
    let mut blocks = Vec::new();
    for y in -1..=32 {
        for z in -4..=4 {
            for x in -4..=4 {
                let d2 = f64::from(x * x + y * y + z * z);
                let inner = d2 < 2.5 * 2.5;
                if !inner && d2 >= 3.5 * 3.5 {
                    continue;
                }
                if y < 0 {
                    blocks.push((
                        center.offset((x, y, z)),
                        if inner { BEDROCK } else { end_stone },
                    ));
                } else if y > 0 {
                    blocks.push((center.offset((x, y, z)), BLOCK_STATE_AIR));
                } else if !inner {
                    blocks.push((center.offset((x, y, z)), BEDROCK));
                } else if !(x == 0 && z == 0) {
                    blocks.push((
                        center.offset((x, y, z)),
                        if active { END_PORTAL } else { BLOCK_STATE_AIR },
                    ));
                }
            }
        }
    }
    for y in 0..=3 {
        blocks.push((center.offset((0, y, 0)), BEDROCK));
    }
    for (facing, dx, dz) in [
        ("north", 0, -1),
        ("east", 1, 0),
        ("south", 0, 1),
        ("west", -1, 0),
    ] {
        let torch = block_state::with(wall_torch, "facing", facing);
        blocks.push((center.offset((dx, 2, dz)), torch));
    }
    blocks
}

/// Orientación de un marco: norte, sur, oeste, este (orden de sus estados).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Facing {
    North,
    South,
    West,
    East,
}

/// `(tiene ojo, orientación)` de un marco, o `None` si no es un marco.
fn frame(state: i32) -> Option<(bool, Facing)> {
    if !(FRAME_FIRST..=FRAME_LAST).contains(&state) {
        return None;
    }
    let offset = state - FRAME_FIRST;
    let facing = [Facing::North, Facing::South, Facing::West, Facing::East][(offset % 4) as usize];
    Some((offset < 4, facing))
}

pub fn is_frame(state: i32) -> bool {
    frame(state).is_some()
}

/// El marco con el ojo puesto, si aún no lo tenía.
pub fn with_eye(state: i32) -> Option<i32> {
    match frame(state) {
        Some((false, _)) => Some(state - 4),
        _ => None,
    }
}

/// Las doce posiciones del anillo de un hueco de 3×3 centrado en `center`, con la
/// orientación que vanilla exige (todas mirando hacia dentro).
fn ring(center: BlockCoord) -> Vec<(BlockCoord, Facing)> {
    let mut cells = Vec::with_capacity(12);
    for along in -1..=1 {
        cells.push((center.offset((along, 0, -2)), Facing::South));
        cells.push((center.offset((along, 0, 2)), Facing::North));
        cells.push((center.offset((-2, 0, along)), Facing::East));
        cells.push((center.offset((2, 0, along)), Facing::West));
    }
    cells
}

/// Tras poner un ojo en `placed`: si el anillo está completo (doce marcos con ojo y
/// mirando hacia dentro), las nueve casillas del portal. Como el patrón de
/// `EndPortalFrameBlock.getOrCreatePortalShape`.
pub fn completed_portal(
    get: &impl Fn(BlockCoord) -> i32,
    placed: BlockCoord,
) -> Option<Vec<BlockCoord>> {
    let mut centers = Vec::new();
    for along in -1..=1 {
        centers.push(placed.offset((along, 0, 2)));
        centers.push(placed.offset((along, 0, -2)));
        centers.push(placed.offset((2, 0, along)));
        centers.push(placed.offset((-2, 0, along)));
    }
    centers.into_iter().find_map(|center| {
        let complete = ring(center)
            .into_iter()
            .all(|(cell, facing)| frame(get(cell)) == Some((true, facing)));
        complete.then(|| {
            let mut cells = Vec::with_capacity(9);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    cells.push(center.offset((dx, 0, dz)));
                }
            }
            cells
        })
    })
}

/// `EndPlatformFeature.createEndPlatform(level, spawn.below(), true)`: obsidiana de
/// 5×5 bajo el punto de llegada y tres capas de aire encima.
pub fn platform_blocks() -> Vec<(BlockCoord, i32)> {
    let base = END_SPAWN.offset((0, -1, 0));
    let mut changes = Vec::with_capacity(100);
    for dx in -2..=2 {
        for dz in -2..=2 {
            for dy in -1..3 {
                let state = if dy == -1 { OBSIDIAN } else { BLOCK_STATE_AIR };
                changes.push((base.offset((dx, dy + 1, dz)), state));
            }
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn la_fuente_solo_tiene_portal_cuando_esta_activa() {
        let center = BlockCoord::new(0, 64, 0);
        let inactive = exit_fountain(center, false);
        let active = exit_fountain(center, true);
        assert!(inactive.iter().all(|&(_, state)| state != END_PORTAL));
        assert_eq!(
            active
                .iter()
                .filter(|&&(_, state)| state == END_PORTAL)
                .count(),
            20
        );
        assert!(active.contains(&(center, BEDROCK)));
        assert_eq!(
            active
                .iter()
                .filter(|&&(_, state)| block_state::is(state, "wall_torch"))
                .count(),
            4
        );
    }

    fn state(eye: bool, facing: Facing) -> i32 {
        let index = match facing {
            Facing::North => 0,
            Facing::South => 1,
            Facing::West => 2,
            Facing::East => 3,
        };
        FRAME_FIRST + index + if eye { 0 } else { 4 }
    }

    #[test]
    fn doce_ojos_abren_el_portal() {
        let center = BlockCoord::new(20, 30, -40);
        let mut blocks: HashMap<BlockCoord, i32> = ring(center)
            .into_iter()
            .map(|(cell, facing)| (cell, state(true, facing)))
            .collect();
        let last = center.offset((1, 0, 2));
        blocks.insert(last, state(false, Facing::North));
        let get = |p: BlockCoord| blocks.get(&p).copied().unwrap_or(BLOCK_STATE_AIR);
        assert!(completed_portal(&get, last).is_none(), "falta un ojo");
        let eyed = with_eye(get(last)).expect("sin ojo");
        blocks.insert(last, eyed);
        let get = |p: BlockCoord| blocks.get(&p).copied().unwrap_or(BLOCK_STATE_AIR);
        let cells = completed_portal(&get, last).expect("portal");
        assert_eq!(cells.len(), 9);
        assert!(cells.contains(&center));
        assert_eq!(with_eye(eyed), None);
    }

    #[test]
    fn un_marco_mal_orientado_no_vale() {
        let center = BlockCoord::new(0, 0, 0);
        let mut blocks: HashMap<BlockCoord, i32> = ring(center)
            .into_iter()
            .map(|(cell, facing)| (cell, state(true, facing)))
            .collect();
        blocks.insert(center.offset((0, 0, -2)), state(true, Facing::North));
        let get = |p: BlockCoord| blocks.get(&p).copied().unwrap_or(BLOCK_STATE_AIR);
        assert!(completed_portal(&get, center.offset((0, 0, 2))).is_none());
    }

    #[test]
    fn la_plataforma_es_de_cinco_por_cinco_en_cuarenta_y_nueve() {
        let changes = platform_blocks();
        let obsidian: Vec<_> = changes.iter().filter(|(_, s)| *s == OBSIDIAN).collect();
        assert_eq!(obsidian.len(), 25);
        assert!(obsidian.iter().all(|(cell, _)| cell.y == 49));
        assert!(changes.contains(&(BlockCoord::new(100, 50, 0), BLOCK_STATE_AIR)));
        assert!(changes.contains(&(BlockCoord::new(102, 52, 2), BLOCK_STATE_AIR)));
    }
}
