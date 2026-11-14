impl WorldState {
    pub fn block_state(&self, position: BlockCoord) -> i32 {
        self.overrides
            .get(&position)
            .copied()
            .unwrap_or_else(|| default_block_state(position.y))
    }

    pub fn set_block_state(&mut self, position: BlockCoord, state: i32) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        if self.block_state(position) == state {
            return false;
        }
        self.overrides.insert(position, state);
        self.dirty = true;
        self.wake_fluid(position);
        true
    }

    pub fn restore_block_state(&mut self, position: BlockCoord, state: i32) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        self.overrides.insert(position, state);
        self.wake_fluid(position);
        true
    }

    pub fn overrides(&self) -> impl Iterator<Item = (BlockCoord, i32)> + '_ {
        self.overrides
            .iter()
            .map(|(position, state)| (*position, *state))
    }

    /// ¿El chunk tiene algún bloque cambiado? Sólo esos necesitan calcular su luz.
    pub fn chunk_is_edited(&self, chunk_x: i32, chunk_z: i32) -> bool {
        self.overrides.keys().any(|position| {
            position.x >> 4 == chunk_x && position.z >> 4 == chunk_z
        })
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn chunk_block_states(&self, chunk_x: i32, chunk_z: i32) -> Vec<i32> {
        let mut states = Vec::with_capacity(SECTION_COUNT * 4096);
        for section in 0..SECTION_COUNT as i32 {
            for local_y in 0..16 {
                for local_z in 0..16 {
                    for local_x in 0..16 {
                        let position = BlockCoord::new(
                            chunk_x * 16 + local_x,
                            MIN_Y + section * 16 + local_y,
                            chunk_z * 16 + local_z,
                        );
                        states.push(self.block_state(position));
                    }
                }
            }
        }
        states
    }
}
