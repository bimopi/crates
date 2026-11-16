use super::neighbor_updates::{self, NeighborBlockUpdate};

const NEIGHBOR_OFFSETS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];
const MAX_NEIGHBOR_UPDATES: usize = 4096;

impl WorldState {
    /// Encola únicamente bloques que tienen una dependencia de soporte conocida.
    pub(super) fn enqueue_neighbor_checks(&mut self, changed: BlockCoord) {
        for position in std::iter::once(changed).chain(
            NEIGHBOR_OFFSETS
                .into_iter()
                .map(|offset| changed.offset(offset)),
        ) {
            if !is_in_world(position.y)
                || !neighbor_updates::needs_neighbor_support(self.block_state(position))
            {
                continue;
            }
            if self.neighbor_check_set.insert(position) {
                self.neighbor_checks.push_back(position);
            }
        }
    }

    /// Revisa las antorchas, cultivos y mitades de puerta afectadas por cambios.
    /// Las roturas en cadena vuelven a entrar en la misma cola y se resuelven este tic.
    pub fn step_neighbor_updates(&mut self) -> Vec<NeighborBlockUpdate> {
        let mut updates = Vec::new();
        for _ in 0..MAX_NEIGHBOR_UPDATES {
            let Some(position) = self.neighbor_checks.pop_front() else {
                break;
            };
            self.neighbor_check_set.remove(&position);
            let old_state = self.block_state(position);
            if old_state == BLOCK_STATE_AIR {
                continue;
            }
            let invalid = neighbor_updates::drop_item_if_unsupported(position, old_state, |near| {
                self.block_state(near)
            });
            let Some(drop_item) = invalid else {
                continue;
            };
            if self.set_block_state(position, BLOCK_STATE_AIR) {
                updates.push(NeighborBlockUpdate {
                    position,
                    old_state,
                    drop_item,
                });
            }
        }
        updates
    }
}
