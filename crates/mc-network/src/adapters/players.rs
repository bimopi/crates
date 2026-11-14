use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::domain::{ItemStack, PlayerSnapshot};
use crate::ports::PlayerRegistry;

pub struct InMemoryPlayers {
    players: Mutex<HashMap<i32, PlayerSnapshot>>,
    next_entity_id: AtomicI32,
}

impl Default for InMemoryPlayers {
    fn default() -> Self {
        Self {
            players: Mutex::new(HashMap::new()),
            next_entity_id: AtomicI32::new(2),
        }
    }
}

impl PlayerRegistry for InMemoryPlayers {
    fn allocate_entity_id(&self) -> i32 {
        self.next_entity_id.fetch_add(1, Ordering::Relaxed)
    }

    fn register(&self, player: PlayerSnapshot) {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(player.entity_id, player);
    }

    fn update_position(&self, entity_id: i32, x: f64, y: f64, z: f64) {
        if let Some(player) = self
            .players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&entity_id)
        {
            player.x = x;
            player.y = y;
            player.z = z;
        }
    }

    fn update_rotation(&self, entity_id: i32, yaw: f32, pitch: f32) {
        if let Some(player) = self
            .players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&entity_id)
        {
            player.yaw = yaw;
            player.pitch = pitch;
        }
    }

    fn update_held(&self, entity_id: i32, held: ItemStack) {
        if let Some(player) = self
            .players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&entity_id)
        {
            player.held = held;
        }
    }

    fn update_equipment(&self, entity_id: i32, offhand: ItemStack, armor: [ItemStack; 4]) {
        if let Some(player) = self
            .players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&entity_id)
        {
            player.offhand = offhand;
            player.armor = armor;
        }
    }

    fn snapshot(&self) -> Vec<PlayerSnapshot> {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    fn remove(&self, entity_id: i32) -> Option<PlayerSnapshot> {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&entity_id)
    }
}
