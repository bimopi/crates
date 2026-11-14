impl WorldState {
    pub fn blocks_body(&self, x: f64, y: f64, z: f64) -> bool {
        self.box_hits_solid(
            x - PLAYER_HALF_WIDTH + BOX_INSET,
            y + BOX_INSET,
            z - PLAYER_HALF_WIDTH + BOX_INSET,
            x + PLAYER_HALF_WIDTH - BOX_INSET,
            y + PLAYER_HEIGHT - BOX_INSET,
            z + PLAYER_HALF_WIDTH - BOX_INSET,
        )
    }

    /// Hay un bloque sólido justo bajo los pies. Pararse en y=64 cuenta; un salto, no.
    pub fn supports_body(&self, x: f64, y: f64, z: f64) -> bool {
        self.box_hits_solid(
            x - PLAYER_HALF_WIDTH + BOX_INSET,
            y - 0.05,
            z - PLAYER_HALF_WIDTH + BOX_INSET,
            x + PLAYER_HALF_WIDTH - BOX_INSET,
            y,
            z + PLAYER_HALF_WIDTH - BOX_INSET,
        )
    }

    /// El destino y el tramo hasta él caben fuera de los bloques sólidos.
    pub fn passage_clear(&self, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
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
        let min_x = x - PLAYER_HALF_WIDTH + BOX_INSET;
        let min_y = y + BOX_INSET;
        let min_z = z - PLAYER_HALF_WIDTH + BOX_INSET;
        let max_x = x + PLAYER_HALF_WIDTH - BOX_INSET;
        let max_y = y + PLAYER_HEIGHT - BOX_INSET;
        let max_z = z + PLAYER_HALF_WIDTH - BOX_INSET;
        let block_x = f64::from(block.x);
        let block_y = f64::from(block.y);
        let block_z = f64::from(block.z);
        min_x < block_x + 1.0
            && max_x > block_x
            && min_y < block_y + 1.0
            && max_y > block_y
            && min_z < block_z + 1.0
            && max_z > block_z
    }

    fn is_solid(&self, position: BlockCoord) -> bool {
        is_in_world(position.y) && self.block_state(position) != BLOCK_STATE_AIR
    }

    fn box_hits_solid(
        &self,
        min_x: f64,
        min_y: f64,
        min_z: f64,
        max_x: f64,
        max_y: f64,
        max_z: f64,
    ) -> bool {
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
                    if self.is_solid(BlockCoord::new(x, y, z)) {
                        return true;
                    }
                }
            }
        }
        false
    }
}
