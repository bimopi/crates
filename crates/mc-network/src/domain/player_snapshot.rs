use super::{ItemStack, Uuid};

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerSnapshot {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    /// `None` mientras cambia de mundo o reaparece; una revisión nueva fuerza un alta nueva.
    pub tracking_epoch: Option<u32>,
    pub held: ItemStack,
    pub offhand: ItemStack,
    /// Armadura en orden pies, piernas, pecho, cabeza.
    pub armor: [ItemStack; 4],
}

impl PlayerSnapshot {
    pub fn position(&self) -> (f64, f64, f64) {
        (self.x, self.y, self.z)
    }
}
