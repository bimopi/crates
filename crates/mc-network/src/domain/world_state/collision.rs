include!("../tables/collision_table.rs");

impl WorldState {
    fn collision_hits(&self, min: (f64, f64, f64), max: (f64, f64, f64)) -> bool {
        // Algunas formas sobresalen de su celda, como las paredes y vallas.
        self.box_hits(
            (min.0 - 0.5, min.1 - 0.5, min.2 - 0.5),
            (max.0 + 0.5, max.1 + 0.5, max.2 + 0.5),
            |cell| {
                if !is_in_world(cell.y) {
                    return false;
                }
                let state = self.block_state(cell);
                // `COLLISION_INDICES` ya tiene la forma exacta de cada uno de los 35.723 estados
                // de vanilla (`BlockBehaviour.getCollisionShape`): hojas, bambú y alfombra de
                // musgo sí colisionan; pasto, flores y fluidos no.
                let shapes = COLLISION_INDICES
                    .get(state as usize)
                    .map_or(COLLISION_SHAPES[1], |&i| COLLISION_SHAPES[usize::from(i)]);
                let (x, y, z) = (f64::from(cell.x), f64::from(cell.y), f64::from(cell.z));
                shapes.iter().any(|b| {
                    min.0 < x + b[3] && max.0 > x + b[0]
                        && min.1 < y + b[4] && max.1 > y + b[1]
                        && min.2 < z + b[5] && max.2 > z + b[2]
                })
            },
        )
    }
    /// Fracción de una caja de jugador visible desde el centro de la explosión,
    /// muestreada en una rejilla de 3×3×3 rayos.
    pub fn explosion_exposure(&self, origin: (f64, f64, f64), feet: (f64, f64, f64)) -> f64 {
        const HORIZONTAL: [f64; 3] = [-0.9, 0.0, 0.9];
        const VERTICAL: [f64; 3] = [0.1, 0.5, 0.9];
        let mut visible = 0;
        let mut total = 0;
        for x in HORIZONTAL {
            for y in VERTICAL {
                for z in HORIZONTAL {
                    total += 1;
                    let target = (
                        feet.0 + x * PLAYER_HALF_WIDTH,
                        feet.1 + y * PLAYER_HEIGHT,
                        feet.2 + z * PLAYER_HALF_WIDTH,
                    );
                    if self.explosion_ray_clear(origin, target) {
                        visible += 1;
                    }
                }
            }
        }
        f64::from(visible) / f64::from(total)
    }

    fn explosion_ray_clear(&self, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
        let dx = to.0 - from.0;
        let dy = to.1 - from.1;
        let dz = to.2 - from.2;
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();
        let steps = (distance / 0.2).ceil().max(1.0) as i32;
        for step in 1..steps {
            let fraction = f64::from(step) / f64::from(steps);
            let position = BlockCoord::new(
                (from.0 + dx * fraction).floor() as i32,
                (from.1 + dy * fraction).floor() as i32,
                (from.2 + dz * fraction).floor() as i32,
            );
            if self.blocks_movement(position) {
                return false;
            }
        }
        true
    }

    pub fn blocks_body(&self, x: f64, y: f64, z: f64) -> bool {
        self.collision_hits(
            (x - PLAYER_HALF_WIDTH + BOX_INSET, y + BOX_INSET, z - PLAYER_HALF_WIDTH + BOX_INSET),
            (x + PLAYER_HALF_WIDTH - BOX_INSET, y + PLAYER_HEIGHT - BOX_INSET, z + PLAYER_HALF_WIDTH - BOX_INSET),
        )
    }

    /// La cabeza está dentro de un bloque de agua. Ahí empieza a bajar el aire.
    pub fn eyes_in_water(&self, x: f64, y: f64, z: f64) -> bool {
        fluid::is_water(self.block_state(BlockCoord::new(
            x.floor() as i32,
            (y + PLAYER_EYE_HEIGHT).floor() as i32,
            z.floor() as i32,
        )))
    }

    /// Algún bloque del cuerpo es agua. Apaga el fuego y anula la caída.
    pub fn body_in_water(&self, x: f64, y: f64, z: f64) -> bool {
        self.body_hits(x, y, z, |position| {
            fluid::is_water(self.block_state(position))
        })
    }

    /// Algún bloque del cuerpo es lava.
    pub fn body_in_lava(&self, x: f64, y: f64, z: f64) -> bool {
        self.body_hits(x, y, z, |position| fluid::is_lava(self.block_state(position)))
    }

    fn body_hits(&self, x: f64, y: f64, z: f64, hit: impl Fn(BlockCoord) -> bool) -> bool {
        self.box_hits(
            (x - PLAYER_HALF_WIDTH + BOX_INSET, y + BOX_INSET, z - PLAYER_HALF_WIDTH + BOX_INSET),
            (x + PLAYER_HALF_WIDTH - BOX_INSET, y + PLAYER_HEIGHT - BOX_INSET, z + PLAYER_HALF_WIDTH - BOX_INSET),
            hit,
        )
    }

    /// Usa la forma de colisión exacta del estado (`COLLISION_SHAPES`) para decidir si
    /// frena rayos de explosión o movimiento.
    fn blocks_movement(&self, position: BlockCoord) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        let state = self.block_state(position);
        let shapes = COLLISION_INDICES
            .get(state as usize)
            .map_or(COLLISION_SHAPES[1], |&i| COLLISION_SHAPES[usize::from(i)]);
        !shapes.is_empty()
    }

    /// Hay un bloque que se puede pisar justo bajo los pies. Pararse en y=64 cuenta;
    /// un salto, no. Las hojas y el pasto no cuentan: el cuerpo los atraviesa, y si
    /// contaran, una caída entre árboles se reiniciaría a media copa.
    pub fn supports_body(&self, x: f64, y: f64, z: f64) -> bool {
        self.collision_hits(
            (x - PLAYER_HALF_WIDTH + BOX_INSET, y - 0.05, z - PLAYER_HALF_WIDTH + BOX_INSET),
            (x + PLAYER_HALF_WIDTH - BOX_INSET, y, z + PLAYER_HALF_WIDTH - BOX_INSET),
        )
    }

    /// El destino y el tramo hasta él caben fuera de los bloques sólidos.
    pub fn passage_clear(&self, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
        if self.segment_clear(from, to) {
            return true;
        }
        // El cliente resuelve los ejes por separado: al subir, primero se eleva;
        // al bajar, puede salir del borde antes de perder altura.
        if !self.blocks_body(to.0, to.1, to.2) {
            let y = from.1.max(to.1);
            let start = (from.0, y, from.2);
            let end = (to.0, y, to.2);
            if self.segment_clear(from, start) && self.segment_clear(end, to) {
                return [(to.0, y, from.2), (from.0, y, to.2)].into_iter().any(|corner| {
                    self.segment_clear(start, corner) && self.segment_clear(corner, end)
                });
            }
        }
        false
    }

    fn segment_clear(&self, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
        let dx = to.0 - from.0;
        let dy = to.1 - from.1;
        let dz = to.2 - from.2;
        let steps = ((dx * dx + dy * dy + dz * dz).sqrt() / 0.3).ceil().max(1.0) as i32;
        for step in 1..=steps {
            let t = f64::from(step) / f64::from(steps);
            if self.blocks_body(from.0 + dx * t, from.1 + dy * t, from.2 + dz * t) {
                return false;
            }
        }
        true
    }

    pub fn placement_hits_body(&self, x: f64, y: f64, z: f64, block: BlockCoord) -> bool {
        self.placement_state_hits_body(x, y, z, block, BLOCK_STATE_STONE)
    }

    /// `BlockItem.canPlace` (`level.isUnobstructed`): comprueba la forma de colisión real
    /// del estado que se coloca contra el cuerpo. Antorchas, botones, polvo de redstone o
    /// flores no tienen colisión y sí se pueden colocar donde está el jugador.
    pub fn placement_state_hits_body(
        &self,
        x: f64,
        y: f64,
        z: f64,
        block: BlockCoord,
        state: i32,
    ) -> bool {
        let shapes = COLLISION_INDICES
            .get(state as usize)
            .map_or(COLLISION_SHAPES[1], |&i| COLLISION_SHAPES[usize::from(i)]);
        if shapes.is_empty() {
            return false;
        }
        let min_x = x - PLAYER_HALF_WIDTH + BOX_INSET;
        let min_y = y + BOX_INSET;
        let min_z = z - PLAYER_HALF_WIDTH + BOX_INSET;
        let max_x = x + PLAYER_HALF_WIDTH - BOX_INSET;
        let max_y = y + PLAYER_HEIGHT - BOX_INSET;
        let max_z = z + PLAYER_HALF_WIDTH - BOX_INSET;
        let block_x = f64::from(block.x);
        let block_y = f64::from(block.y);
        let block_z = f64::from(block.z);
        shapes.iter().any(|b| {
            min_x < block_x + b[3]
                && max_x > block_x + b[0]
                && min_y < block_y + b[4]
                && max_y > block_y + b[1]
                && min_z < block_z + b[5]
                && max_z > block_z + b[2]
        })
    }

    fn is_solid(&self, position: BlockCoord) -> bool {
        is_in_world(position.y) && self.block_state(position) != BLOCK_STATE_AIR
    }

    fn box_hits(&self, min: (f64, f64, f64), max: (f64, f64, f64), hit: impl Fn(BlockCoord) -> bool) -> bool {
        let (min_x, min_y, min_z) = min;
        let (max_x, max_y, max_z) = max;
        if max_x <= min_x || max_y <= min_y || max_z <= min_z {
            return false;
        }
        let x0 = min_x.floor() as i32;
        let y0 = min_y.floor() as i32;
        let z0 = min_z.floor() as i32;
        let x1 = (max_x - 1e-9).floor() as i32;
        let y1 = (max_y - 1e-9).floor() as i32;
        let z1 = (max_z - 1e-9).floor() as i32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if hit(BlockCoord::new(x, y, z)) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod explosion_exposure_tests {
    use super::*;

    #[test]
    fn a_solid_wall_blocks_explosion_exposure() {
        let mut world = WorldState::flat();
        let origin = (0.5, 64.5, 0.5);
        let player = (4.5, 64.0, 0.5);
        assert_eq!(world.explosion_exposure(origin, player), 1.0);

        for x in 2..=3 {
            for y in 64..=65 {
                world.set_block_state(BlockCoord::new(x, y, 0), BLOCK_STATE_STONE);
            }
        }
        assert_eq!(world.explosion_exposure(origin, player), 0.0);
    }
}
