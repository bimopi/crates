use std::time::Duration;

use super::block_breaking;
use super::redstone_states::{is_lever_powered, wire_power};
use super::survival;
use super::{BlockCoord, ClientboundPacket, Uuid};

/// Estados del bloque de TNT: `unstable=false` (por defecto) y `unstable=true`.
pub const TNT_STATES: &[i32] = &[3833, 3834];
/// Tipo de entidad `minecraft:tnt` en el registro de 26.3.
pub const TNT_ENTITY_TYPE: i32 = 136;
/// Cuatro segundos de mecha, como vanilla.
pub const FUSE: Duration = Duration::from_millis(4000);
/// Mecha del TNT que la explosión enciende en vez de destruir.
pub const CHAIN_FUSE: Duration = Duration::from_millis(1000);
pub const RADIUS: i32 = 4;
/// Por encima de esta dureza el bloque sobrevive a la explosión (la obsidiana es 50).
const BLAST_HARDNESS_LIMIT: f32 = 50.0;
const NEIGHBOURS: [(i32, i32, i32); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
];

pub fn is_tnt(state: i32) -> bool {
    TNT_STATES.contains(&state)
}

/// Los seis vecinos de `position`.
pub fn neighbours(position: BlockCoord) -> [BlockCoord; 6] {
    NEIGHBOURS.map(|delta| position.offset(delta))
}

/// Hay una palanca encendida o polvo con energía junto a `position`.
pub fn powered(state_at: impl Fn(BlockCoord) -> i32, position: BlockCoord) -> bool {
    neighbours(position).into_iter().any(|near| {
        let state = state_at(near);
        is_lever_powered(state) || wire_power(state).is_some_and(|power| power > 0)
    })
}

/// Todas las casillas de la esfera de radio `RADIUS` alrededor de `center`, incluida la central.
pub fn explosion_cells(center: BlockCoord) -> Vec<BlockCoord> {
    let mut cells = Vec::new();
    for dx in -RADIUS..=RADIUS {
        for dy in -RADIUS..=RADIUS {
            for dz in -RADIUS..=RADIUS {
                if dx * dx + dy * dy + dz * dz <= RADIUS * RADIUS {
                    cells.push(center.offset((dx, dy, dz)));
                }
            }
        }
    }
    cells
}

/// Si la explosión puede quitar el bloque: rompible y menos duro que la obsidiana.
pub fn destructible(state: i32) -> bool {
    survival::break_time(state, None).is_some()
        && block_breaking::block_breaking(state)
            .is_some_and(|block| block.hardness < BLAST_HARDNESS_LIMIT)
}

/// Paquete que muestra un TNT encendido en `position`, centrado en su bloque.
pub fn add_entity_packet(entity_id: i32, position: BlockCoord) -> ClientboundPacket {
    ClientboundPacket::AddEntity {
        entity_id,
        uuid: Uuid::from_u128(0x7A00_0000_0000_0000 | u128::from(entity_id as u32)),
        entity_type: TNT_ENTITY_TYPE,
        x: f64::from(position.x) + 0.5,
        y: f64::from(position.y),
        z: f64::from(position.z) + 0.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::redstone_states::{wire_state, LEVER_POWERED, LEVER_UNPOWERED};

    #[test]
    fn both_tnt_states_are_tnt_and_air_or_stone_are_not() {
        assert!(is_tnt(3833));
        assert!(is_tnt(3834));
        assert!(!is_tnt(0));
        assert!(!is_tnt(1));
    }

    #[test]
    fn the_blast_is_a_sphere_of_257_cells() {
        let centre = BlockCoord::new(0, 64, 0);
        let cells = explosion_cells(centre);
        assert_eq!(cells.len(), 257);
        assert!(cells.contains(&centre));
        assert!(cells.contains(&BlockCoord::new(4, 64, 0)));
        assert!(!cells.contains(&BlockCoord::new(4, 65, 0)));
    }

    #[test]
    fn stone_is_destroyed_but_obsidian_and_bedrock_are_not() {
        assert!(destructible(1));
        assert!(!destructible(4925));
        assert!(!destructible(88));
        assert!(!destructible(0));
    }

    #[test]
    fn a_lit_lever_or_charged_dust_next_to_tnt_powers_it() {
        let tnt = BlockCoord::new(0, 64, 0);
        let lever = tnt.offset((0, 1, 0));
        assert!(powered(
            |near| if near == lever { LEVER_POWERED[0] } else { 0 },
            tnt
        ));
        assert!(!powered(
            |near| if near == lever { LEVER_UNPOWERED[0] } else { 0 },
            tnt
        ));
        let wire = tnt.offset((1, 0, 0));
        let charged = wire_state(5, [false; 4]).expect("estado de polvo");
        assert!(powered(|near| if near == wire { charged } else { 0 }, tnt));
        let empty = wire_state(0, [false; 4]).expect("estado de polvo");
        assert!(!powered(|near| if near == wire { empty } else { 0 }, tnt));
        assert!(!powered(|_| 0, tnt));
    }
}
