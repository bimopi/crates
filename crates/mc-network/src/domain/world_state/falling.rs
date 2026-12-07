/// `FallingBlock.isFree`: un bloque que cae atraviesa aire, fuego, fluidos y bloques
/// reemplazables (como hierba o nieve fina).
fn falling_is_free(state: i32) -> bool {
    state == BLOCK_STATE_AIR
        || fluid::is_fluid(state)
        || super::block_state::in_tag(state, super::block_state::tag::FIRE)
        || super::block_state::in_tag(state, super::block_state::tag::REPLACEABLE)
}

impl WorldState {
    /// Enciende un TNT en el centro de `position`, quieto, con `fuse` tics de mecha.
    pub fn prime(&mut self, entity_id: i32, position: BlockCoord, fuse: i32) {
        self.primed.push(PrimedTnt {
            entity_id,
            body: PrimedBody {
                x: f64::from(position.x) + 0.5,
                y: f64::from(position.y),
                z: f64::from(position.z) + 0.5,
                vx: 0.0,
                vy: 0.0,
                vz: 0.0,
                on_ground: false,
            },
            fuse,
        });
    }

    pub fn primed(&self) -> &[PrimedTnt] {
        &self.primed
    }

    pub fn primed_mut(&mut self) -> &mut Vec<PrimedTnt> {
        &mut self.primed
    }

    /// Convierte en entidad el bloque que cae en `position` y devuelve sus datos
    /// para anunciarlo: `(id de entidad, estado, x, y, z)`. `None` si no cae.
    pub fn start_falling(
        &mut self,
        entity_id: i32,
        position: BlockCoord,
    ) -> Option<(i32, i32, f64, f64, f64)> {
        if !is_in_world(position.y) {
            return None;
        }
        let state = self.block_state(position);
        if !is_falling(state) {
            return None;
        }
        if !self.set_block_state(position, BLOCK_STATE_AIR) {
            return None;
        }
        let x = f64::from(position.x) + 0.5;
        let y = f64::from(position.y);
        let z = f64::from(position.z) + 0.5;
        self.falling.push(FallingBlock {
            entity_id,
            uuid: falling_entity_uuid(entity_id),
            state,
            body: PrimedBody {
                x,
                y,
                z,
                vx: 0.0,
                vy: 0.0,
                vz: 0.0,
                on_ground: false,
            },
            sent_y: y,
        });
        Some((entity_id, state, x, y, z))
    }

    /// Si en `position` hay un bloque que cae y la casilla de debajo no es sólida,
    /// lo suelta. Es la regla que se llama tras cambiar un bloque, para esa casilla
    /// y para la de encima.
    pub fn check_falling(
        &mut self,
        entity_id: i32,
        position: BlockCoord,
    ) -> Option<(i32, i32, f64, f64, f64)> {
        if !is_in_world(position.y) || !is_falling(self.block_state(position)) {
            return None;
        }
        if !falling_is_free(self.block_state(position.offset((0, -1, 0)))) {
            return None;
        }
        self.start_falling(entity_id, position)
    }

    /// Avanza `ticks` tics los bloques que caen: caen, aterrizan y se colocan (o
    /// sueltan su objeto si la casilla de destino está ocupada).
    pub fn step_falling(&mut self, ticks: u32) -> FallingEvents {
        let mut events = FallingEvents::default();
        for _ in 0..ticks {
            self.simulate_falling_tick(&mut events);
        }
        events
    }

    pub fn falling(&self) -> &[FallingBlock] {
        &self.falling
    }

    fn simulate_falling_tick(&mut self, events: &mut FallingEvents) {
        let falling = std::mem::take(&mut self.falling);
        let mut survivors = Vec::with_capacity(falling.len());
        for mut block in falling {
            let cell = BlockCoord::new(
                block.body.x.floor() as i32,
                block.body.y.floor() as i32,
                block.body.z.floor() as i32,
            );
            // Fuera de la distancia de simulación el bloque queda congelado.
            if !self.is_simulated(cell) {
                survivors.push(block);
                continue;
            }
            let before = (block.body.x, block.body.y, block.body.z);
            tnt::step(&mut block.body, |cell| {
                !falling_is_free(self.block_state(cell))
            });
            let after = (block.body.x, block.body.y, block.body.z);
            if before != after {
                block.sent_y = after.1;
                events.moved.push((block.entity_id, after.1));
            }
            if !block.body.on_ground {
                // Por debajo del vacío ya no hay suelo que encontrar: se retira en vez de
                // caer para siempre mandando su posición a todos cada tic.
                if block.body.y < f64::from(MIN_Y) - 64.0 {
                    events.removed.push(block.entity_id);
                } else {
                    survivors.push(block);
                }
                continue;
            }
            let cell = BlockCoord::new(
                block.body.x.floor() as i32,
                block.body.y.floor() as i32,
                block.body.z.floor() as i32,
            );
            if falling_is_free(self.block_state(cell)) {
                if self.set_block_state(cell, block.state) {
                    events.placed.push((cell, block.state));
                }
            } else if let Some(item) = block_items::item_for_state(block.state) {
                let drop = GroundDrop::new(
                    block.entity_id,
                    block.uuid,
                    block.body.x,
                    block.body.y,
                    block.body.z,
                    ItemStack::one(item),
                );
                self.spawn_drop(drop);
                events.dropped.push(drop);
            }
            events.removed.push(block.entity_id);
            events.pending.push(cell.offset((0, 1, 0)));
        }
        self.falling = survivors;
    }
}
