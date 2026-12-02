//! Aplicar muchos cambios de bloque de golpe (`/setblock`, `/fill`, `/clone`): se
//! escriben en el mundo con un solo candado, se anuncian agrupados por sección
//! (`SectionBlocksUpdate`, uno por cada 16³ en vez de un paquete por bloque) y la luz
//! se recalcula una vez por chunk afectado, no una vez por bloque.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;

use super::Host;
use crate::domain::server_packets::ServerPacket;
use crate::domain::{light_dependents, BlockCoord, ClientboundPacket};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlockChangeSummary {
    /// Bloques que cambiaron de verdad.
    pub changed: usize,
    /// Paquetes de bloque enviados (uno por sección, o uno suelto).
    pub packets: usize,
    pub light_chunks: usize,
}

/// Escribe y anuncia los cambios. Los que no cambian nada se ignoran.
pub fn apply_block_changes(
    host: &mut Host<'_>,
    changes: &[(BlockCoord, i32)],
) -> BlockChangeSummary {
    let applied: Vec<(BlockCoord, i32)> = {
        let mut world = host.world().lock().unwrap_or_else(PoisonError::into_inner);
        changes
            .iter()
            .copied()
            .filter(|(position, state)| world.set_block_state(*position, *state))
            .collect()
    };
    let mut summary = BlockChangeSummary {
        changed: applied.len(),
        ..BlockChangeSummary::default()
    };
    if applied.is_empty() {
        return summary;
    }
    let packets = section_packets(&applied);
    summary.packets = packets.len();
    for packet in packets {
        host.broadcast(&packet);
    }
    let mut chunks = BTreeSet::new();
    for (position, _) in &applied {
        chunks.extend(light_dependents(*position));
    }
    let chunks: Vec<(i32, i32)> = chunks.into_iter().collect();
    summary.light_chunks = chunks.len();
    let lights: Vec<((i32, i32), crate::domain::light::ChunkLight)> = {
        let mut world = host.world().lock().unwrap_or_else(PoisonError::into_inner);
        world.prefill_light(&chunks);
        chunks
            .iter()
            .map(|&(x, z)| ((x, z), world.light_for_chunk(x, z)))
            .collect()
    };
    for ((x, z), light) in lights {
        host.broadcast(&ClientboundPacket::LightUpdate { x, z, light });
    }
    summary
}

/// Agrupa los cambios por sección: un `BlockUpdate` si en la sección solo cambió uno,
/// un `SectionBlocksUpdate` si fueron varios (`ChunkHolder.broadcastChanges`).
pub fn section_packets(changes: &[(BlockCoord, i32)]) -> Vec<ClientboundPacket> {
    let mut sections: BTreeMap<(i32, i32, i32), Vec<(BlockCoord, i32)>> = BTreeMap::new();
    for (position, state) in changes {
        let key = (
            position.x.div_euclid(16),
            position.y.div_euclid(16),
            position.z.div_euclid(16),
        );
        sections.entry(key).or_default().push((*position, *state));
    }
    sections
        .into_iter()
        .map(|(section, cells)| {
            if cells.len() == 1 {
                let (position, state) = cells[0];
                return ClientboundPacket::BlockUpdate { position, state };
            }
            let changes = cells
                .into_iter()
                .map(|(position, state)| {
                    let local = ((position.x.rem_euclid(16) as u16) << 8)
                        | ((position.z.rem_euclid(16) as u16) << 4)
                        | position.y.rem_euclid(16) as u16;
                    (local, state)
                })
                .collect();
            ClientboundPacket::Server(ServerPacket::SectionBlocksUpdate { section, changes })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_group_by_section_and_single_cells_stay_block_updates() {
        let changes = vec![
            (BlockCoord::new(0, 64, 0), 1),
            (BlockCoord::new(15, 79, 15), 2),
            (BlockCoord::new(-1, 64, 0), 3),
        ];
        let packets = section_packets(&changes);
        assert_eq!(packets.len(), 2);
        assert!(packets.contains(&ClientboundPacket::BlockUpdate {
            position: BlockCoord::new(-1, 64, 0),
            state: 3
        }));
        assert!(packets.contains(&ClientboundPacket::Server(
            ServerPacket::SectionBlocksUpdate {
                section: (0, 4, 0),
                changes: vec![(0x000, 1), (0xfff, 2)],
            }
        )));
    }
}
