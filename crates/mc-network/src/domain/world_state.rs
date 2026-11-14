use std::collections::HashMap;
use std::time::Instant;

use super::flat_world::{MIN_Y, SECTION_COUNT, WORLD_HEIGHT, default_block_state};
use super::{BlockCoord, ItemStack, Uuid};

const DROP_LIFETIME_TICKS: u32 = 6_000;
const PICKUP_DISTANCE_SQUARED: f64 = 4.0;

#[derive(Debug, Clone, Copy)]
pub struct GroundDrop {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub stack: ItemStack,
    age: u32,
}

impl GroundDrop {
    pub fn new(entity_id: i32, uuid: Uuid, x: f64, y: f64, z: f64, stack: ItemStack) -> Self {
        Self {
            entity_id,
            uuid,
            x,
            y,
            z,
            stack,
            age: 0,
        }
    }
}

#[derive(Debug)]
pub struct WorldState {
    overrides: HashMap<BlockCoord, i32>,
    dirty: bool,
    time: i64,
    difficulty: i32,
    drops: Vec<GroundDrop>,
    drops_aged_at: Option<Instant>,
}

impl Default for WorldState {
    fn default() -> Self {
        Self {
            overrides: HashMap::new(),
            dirty: false,
            time: 0,
            difficulty: 2,
            drops: Vec::new(),
            drops_aged_at: None,
        }
    }
}

impl WorldState {
    pub fn time(&self) -> i64 {
        self.time
    }

    pub fn set_time(&mut self, ticks: i64) {
        self.time = ticks;
    }

    pub fn difficulty(&self) -> i32 {
        self.difficulty
    }

    pub fn set_difficulty(&mut self, level: i32) {
        self.difficulty = level.clamp(0, 3);
    }

    pub fn spawn_drop(&mut self, drop: GroundDrop) {
        self.drops.push(drop);
    }

    pub fn drops(&self) -> &[GroundDrop] {
        &self.drops
    }

    pub fn drops_near(&self, x: f64, y: f64, z: f64) -> Vec<GroundDrop> {
        self.drops
            .iter()
            .copied()
            .filter(|drop| {
                let dx = drop.x - x;
                let dy = drop.y - (y + 0.5);
                let dz = drop.z - z;
                dx * dx + dy * dy + dz * dz <= PICKUP_DISTANCE_SQUARED
            })
            .collect()
    }

    pub fn remove_drop(&mut self, entity_id: i32) -> Option<GroundDrop> {
        let index = self.drops.iter().position(|drop| drop.entity_id == entity_id)?;
        Some(self.drops.remove(index))
    }

    /// Avanza la vida de los objetos del suelo una sola vez, aunque lo llamen varias sesiones.
    pub fn age_drops(&mut self, now: Instant) -> Vec<i32> {
        let Some(last) = self.drops_aged_at else {
            self.drops_aged_at = Some(now);
            return Vec::new();
        };
        let elapsed = now.saturating_duration_since(last);
        let ticks = u32::try_from(elapsed.as_millis() / 50).unwrap_or(u32::MAX);
        if ticks == 0 {
            return Vec::new();
        }
        self.drops_aged_at = Some(now);
        let mut removed = Vec::new();
        self.drops.retain(|drop| {
            let age = drop.age.saturating_add(ticks);
            if age >= DROP_LIFETIME_TICKS {
                removed.push(drop.entity_id);
                false
            } else {
                true
            }
        });
        for drop in &mut self.drops {
            drop.age = drop.age.saturating_add(ticks);
        }
        removed
    }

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
        true
    }

    pub fn restore_block_state(&mut self, position: BlockCoord, state: i32) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        self.overrides.insert(position, state);
        true
    }

    pub fn overrides(&self) -> impl Iterator<Item = (BlockCoord, i32)> + '_ {
        self.overrides.iter().map(|(position, state)| (*position, *state))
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
                        let position = BlockCoord::new(chunk_x * 16 + local_x, MIN_Y + section * 16 + local_y, chunk_z * 16 + local_z);
                        states.push(self.block_state(position));
                    }
                }
            }
        }
        states
    }
}

pub fn is_in_world(y: i32) -> bool {
    y >= MIN_Y && y < MIN_Y + WORLD_HEIGHT as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeating_a_block_does_not_mark_the_world_dirty() {
        let mut world = WorldState::default();
        assert!(!world.set_block_state(BlockCoord::new(0, 64, 0), 0));
        assert!(world.set_block_state(BlockCoord::new(0, 63, 0), 0));
        assert!(world.take_dirty());
        assert!(!world.set_block_state(BlockCoord::new(0, 63, 0), 0));
        assert!(!world.take_dirty());
    }
}
