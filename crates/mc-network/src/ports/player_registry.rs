use crate::domain::{ItemStack, PlayerSnapshot};

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerDamage {
    pub amount: f32,
    pub message: String,
}

pub trait PlayerRegistry {
    fn allocate_entity_id(&self) -> i32;
    fn register(&self, player: PlayerSnapshot);
    fn update_position(&self, entity_id: i32, x: f64, y: f64, z: f64);
    fn update_rotation(&self, entity_id: i32, yaw: f32, pitch: f32);
    fn update_held(&self, entity_id: i32, held: ItemStack);
    fn update_equipment(&self, entity_id: i32, offhand: ItemStack, armor: [ItemStack; 4]);
    fn enqueue_damage(&self, entity_id: i32, damage: PlayerDamage);
    fn take_damage(&self, entity_id: i32) -> Vec<PlayerDamage>;
    fn snapshot(&self) -> Vec<PlayerSnapshot>;
    fn remove(&self, entity_id: i32) -> Option<PlayerSnapshot>;
}
