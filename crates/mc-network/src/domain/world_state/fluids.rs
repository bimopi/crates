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

impl WorldState {
    /// Marca `position` y sus seis vecinas como celdas a revisar por el flujo.
    /// Se llama tras cambiar un bloque y desde el propio paso de fluidos.
    pub fn wake_fluid(&mut self, position: BlockCoord) {
        for cell in std::iter::once(position).chain(fluid_neighbours(position)) {
            if self.fluid_pending.insert(cell) {
                self.fluids.push(cell);
            }
        }
    }

    /// Avanza un paso del flujo: cada celda pendiente ajusta su nivel o se seca,
    /// y deja fluido en las casillas de al lado que estén en aire. Las celdas que
    /// se acaban de tocar no se vuelven a procesar en esta llamada: se despiertan
    /// para la siguiente, así el flujo avanza una generación por paso.
    /// Devuelve los cambios `(posición, estado)` para anunciarlos.
    pub fn step_fluids(&mut self) -> Vec<(BlockCoord, i32)> {
        let pending = std::mem::take(&mut self.fluids);
        self.fluid_pending.clear();
        let mut changes = Vec::new();
        let mut wakes = Vec::new();
        let mut written: HashSet<BlockCoord> = HashSet::new();
        for position in pending.into_iter().take(MAX_FLUID_UPDATES) {
            if written.contains(&position) {
                continue;
            }
            let state = self.block_state(position);
            if !fluid::is_fluid(state) {
                continue;
            }
            let above = self.block_state(position.offset((0, 1, 0)));
            let sides = [
                self.block_state(position.offset((0, 0, -1))),
                self.block_state(position.offset((0, 0, 1))),
                self.block_state(position.offset((-1, 0, 0))),
                self.block_state(position.offset((1, 0, 0))),
            ];
            match fluid::settle(state, above, sides) {
                None => {
                    if self.set_block_state(position, BLOCK_STATE_AIR) {
                        changes.push((position, BLOCK_STATE_AIR));
                        wakes.push(position);
                        written.insert(position);
                    }
                    // Una celda seca ya no derrama.
                    continue;
                }
                Some(next) => {
                    if next != state && self.set_block_state(position, next) {
                        changes.push((position, next));
                        wakes.push(position);
                        written.insert(position);
                    }
                }
            }
            let below = self.block_state(position.offset((0, -1, 0)));
            for (index, new_state) in fluid::spread(state, below, sides) {
                let cell = match index {
                    0 => position.offset((0, -1, 0)),
                    1 => position.offset((0, 0, -1)),
                    2 => position.offset((0, 0, 1)),
                    3 => position.offset((-1, 0, 0)),
                    _ => position.offset((1, 0, 0)),
                };
                if self.set_block_state(cell, new_state) {
                    changes.push((cell, new_state));
                    wakes.push(cell);
                    written.insert(cell);
                }
            }
        }
        for cell in wakes {
            self.wake_fluid(cell);
        }
        changes
    }
}
