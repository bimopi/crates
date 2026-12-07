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

/// Piedra, adoquín u obsidiana: lo que deja el contacto de lava y agua.
fn reaction_solid(state: i32) -> bool {
    state == BLOCK_STATE_STONE || state == fluid::COBBLESTONE || state == fluid::OBSIDIAN
}

/// Una celda puede recibir varias escrituras en el mismo tic. Si una es el
/// sólido de la reacción, esa gana: si no, el aire o el fluido que se anota
/// después borra la piedra, el adoquín o la obsidiana en cuanto aparecen.
fn collapse_writes(writes: Vec<(BlockCoord, i32)>) -> Vec<(BlockCoord, i32)> {
    let mut order = Vec::new();
    let mut chosen = HashMap::new();
    for (cell, state) in writes {
        if let Some(previous) = chosen.get(&cell).copied() {
            if reaction_solid(previous) && !reaction_solid(state) {
                continue;
            }
        } else {
            order.push(cell);
        }
        chosen.insert(cell, state);
    }
    order
        .into_iter()
        .map(|cell| (cell, chosen[&cell]))
        .collect()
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
        let mut pending = pending.into_iter();
        let batch: Vec<_> = pending.by_ref().take(MAX_FLUID_UPDATES).collect();
        // Solo salen del conjunto las celdas de este lote. Las que esperan al siguiente
        // tic siguen marcadas: si no, cada `wake_fluid` las volvía a encolar y en una
        // inundación grande la cola se llenaba de duplicados y nunca se ponía al día.
        for cell in &batch {
            self.fluid_pending.remove(cell);
        }
        self.fluids.extend(pending);

        let fast_lava = self.dimension == super::dimensions::Dimension::Nether;
        let convert_water = self.game_rules.bool("water_source_conversion");
        let convert_lava = self.game_rules.bool("lava_source_conversion");
        let mut writes: Vec<(BlockCoord, i32)> = Vec::new();
        let mut deferred = Vec::new();
        for position in batch {
            // Como los tics programados de vanilla: un fluido lejos de todo jugador (fuera
            // de la distancia de simulación) espera en la cola hasta que alguien se acerque.
            if !self.is_simulated(position) {
                deferred.push(position);
                continue;
            }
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
            let can_convert = if fluid::is_water(state) {
                convert_water
            } else {
                convert_lava
            };
            match fluid::settle_with_rules(state, above, below, sides, can_convert, fast_lava) {
                // Una celda seca desaparece y ya no derrama.
                None => writes.push((position, BLOCK_STATE_AIR)),
                Some(next) => {
                    if next != state {
                        writes.push((position, next));
                    }
                    for (index, new_state) in fluid::spread_in(next, below, sides, fast_lava) {
                        writes.push((spread_target(position, index), new_state));
                    }
                }
            }
        }

        for cell in deferred {
            if self.fluid_pending.insert(cell) {
                self.fluids.push(cell);
            }
        }
        let mut changes = Vec::new();
        for (cell, state) in collapse_writes(writes) {
            // Un bloque ya sólido (el que acaba de colocar el jugador, u otro
            // producto de la reacción) no se sustituye por aire ni por fluido.
            let current = self.block_state(cell);
            if current != BLOCK_STATE_AIR && !fluid::is_fluid(current) {
                continue;
            }
            if self.set_block_state(cell, state) {
                changes.push((cell, state));
            }
        }
        changes
    }
}
