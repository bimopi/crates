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
        self.index_override(position, state);
        self.dirty = true;
        self.wake_fluid(position);
        true
    }

    pub fn restore_block_state(&mut self, position: BlockCoord, state: i32) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        self.overrides.insert(position, state);
        self.index_override(position, state);
        self.wake_fluid(position);
        true
    }

    fn index_override(&mut self, position: BlockCoord, state: i32) {
        let y = (position.y - MIN_Y) as usize;
        let index = (y / 16) * 4096
            + (y % 16) * 256
            + position.z.rem_euclid(16) as usize * 16
            + position.x.rem_euclid(16) as usize;
        self.chunk_overrides
            .entry((position.x.div_euclid(16), position.z.div_euclid(16)))
            .or_default()
            .insert(index, state);
    }

    pub fn overrides(&self) -> impl Iterator<Item = (BlockCoord, i32)> + '_ {
        self.overrides
            .iter()
            .map(|(position, state)| (*position, *state))
    }

    /// ¿El chunk tiene algún bloque cambiado? Sólo esos necesitan calcular su luz.
    pub fn chunk_is_edited(&self, chunk_x: i32, chunk_z: i32) -> bool {
        self.chunk_overrides.contains_key(&(chunk_x, chunk_z))
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn chunk_block_states(&self, chunk_x: i32, chunk_z: i32) -> Vec<i32> {
        let mut states = Vec::with_capacity(SECTION_COUNT * 4096);
        for section in 0..SECTION_COUNT {
            for local_y in 0..16 {
                let y = MIN_Y + section as i32 * 16 + local_y;
                states.extend(std::iter::repeat_n(default_block_state(y), 256));
            }
        }
        if let Some(overrides) = self.chunk_overrides.get(&(chunk_x, chunk_z)) {
            for (&index, &state) in overrides {
                states[index] = state;
            }
        }
        states
    }
}
