use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::domain::{ItemStack, PlayerSnapshot};
use crate::ports::{PlayerDamage, PlayerRegistry};

pub struct InMemoryPlayers {
    players: Mutex<HashMap<i32, PlayerSnapshot>>,
    pending_damage: Mutex<HashMap<i32, Vec<PlayerDamage>>>,
    /// Jugadores a los que no se puede atacar (creativo o muertos).
    invulnerable: Mutex<HashSet<i32>>,
    next_entity_id: AtomicI32,
}

impl Default for InMemoryPlayers {
    fn default() -> Self {
        Self {
            players: Mutex::new(HashMap::new()),
            pending_damage: Mutex::new(HashMap::new()),
            invulnerable: Mutex::new(HashSet::new()),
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

    fn update_motion(
        &self,
        entity_id: i32,
        position: Option<(f64, f64, f64)>,
        rotation: Option<(f32, f32)>,
        on_ground: bool,
    ) {
        let mut players = self.players.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(player) = players.get_mut(&entity_id) {
            if let Some((x, y, z)) = position {
                (player.x, player.y, player.z) = (x, y, z);
            }
            if let Some((yaw, pitch)) = rotation {
                (player.yaw, player.pitch) = (yaw, pitch);
            }
            player.on_ground = on_ground;
        }
    }

    fn set_tracking_epoch(&self, entity_id: i32, epoch: Option<u32>) {
        let mut players = self.players.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(player) = players.get_mut(&entity_id) {
            player.tracking_epoch = epoch;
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

    fn enqueue_damage(&self, entity_id: i32, damage: PlayerDamage) {
        let players = self
            .players
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if players.contains_key(&entity_id) {
            self.pending_damage
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(entity_id)
                .or_default()
                .push(damage);
        }
    }

    fn take_damage(&self, entity_id: i32) -> Vec<PlayerDamage> {
        self.pending_damage
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&entity_id)
            .unwrap_or_default()
    }

    fn get(&self, entity_id: i32) -> Option<PlayerSnapshot> {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&entity_id)
            .cloned()
    }

    fn count(&self) -> usize {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    fn set_vulnerable(&self, entity_id: i32, vulnerable: bool) {
        let mut invulnerable = self.invulnerable.lock().unwrap_or_else(PoisonError::into_inner);
        if vulnerable {
            invulnerable.remove(&entity_id);
        } else {
            invulnerable.insert(entity_id);
        }
    }

    fn is_vulnerable(&self, entity_id: i32) -> bool {
        !self
            .invulnerable
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&entity_id)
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
        let removed = self
            .players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&entity_id);
        if removed.is_some() {
            self.pending_damage
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&entity_id);
            self.invulnerable
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&entity_id);
        }
        removed
    }
}
