/// Tope de celdas que se revisan en una llamada, para acotar el trabajo por tic.
const MAX_FLUID_UPDATES: usize = 4096;

/// Las seis celdas vecinas (arriba, abajo y los cuatro lados).
fn fluid_neighbours(position: BlockCoord) -> [BlockCoord; 6] {
    [
        position.offset((0, 1, 0)),
        position.offset((0, -1, 0)),
        position.offset((0, 0, -1)),
        position.offset((0, 0, 1)),
        position.offset((-1, 0, 0)),
        position.offset((1, 0, 0)),
    ]
}

/// Celda a la que apunta el índice de `fluid::spread`.
fn spread_target(position: BlockCoord, index: usize) -> BlockCoord {
    match index {
        0 => position.offset((0, -1, 0)),
        1 => position.offset((0, 0, -1)),
        2 => position.offset((0, 0, 1)),
        3 => position.offset((-1, 0, 0)),
        _ => position.offset((1, 0, 0)),
    }
}

impl WorldState {
    /// Marca los fluidos en `position` y sus seis vecinas para revisar su flujo.
    pub fn wake_fluid(&mut self, position: BlockCoord) {
        for cell in std::iter::once(position).chain(fluid_neighbours(position)) {
            if fluid::is_fluid(self.block_state(cell)) && self.fluid_pending.insert(cell) {
                self.fluids.push(cell);
            }
        }
    }

    /// Avanza un tic del flujo. Cada decisión se toma sobre el mundo tal como estaba
    /// al empezar el tic, y los cambios se aplican al final: así el orden en que se
    /// revisan las celdas no altera el resultado. Lo que cambia despierta a sus
    /// vecinos para el siguiente tic. Devuelve los cambios `(posición, estado)`.
    pub fn step_fluids(&mut self) -> Vec<(BlockCoord, i32)> {
        let pending = std::mem::take(&mut self.fluids);
        self.fluid_pending.clear();
        let mut pending = pending.into_iter();
        let batch: Vec<_> = pending.by_ref().take(MAX_FLUID_UPDATES).collect();
        self.fluids.extend(pending);

        let mut writes: Vec<(BlockCoord, i32)> = Vec::new();
        for position in batch {
            let state = self.block_state(position);
            if !fluid::is_fluid(state) {
                continue;
            }
            let above = self.block_state(position.offset((0, 1, 0)));
            let below = self.block_state(position.offset((0, -1, 0)));
            let sides = [
                self.block_state(position.offset((0, 0, -1))),
                self.block_state(position.offset((0, 0, 1))),
                self.block_state(position.offset((-1, 0, 0))),
                self.block_state(position.offset((1, 0, 0))),
            ];
            // Agua al lado o encima: la lava se apaga y no sigue fluyendo.
            if let Some(solid) = fluid::lava_quenched(state, above, sides) {
                writes.push((position, solid));
                continue;
            }
            match fluid::settle(state, above, sides) {
                // Una celda seca desaparece y ya no derrama.
                None => writes.push((position, BLOCK_STATE_AIR)),
                Some(next) => {
                    if next != state {
                        writes.push((position, next));
                    }
                    for (index, new_state) in fluid::spread(next, below, sides) {
                        writes.push((spread_target(position, index), new_state));
                    }
                }
            }
        }

        let mut changes = Vec::new();
        for (cell, state) in writes {
            if self.set_block_state(cell, state) {
                changes.push((cell, state));
            }
        }
        changes
    }
}
