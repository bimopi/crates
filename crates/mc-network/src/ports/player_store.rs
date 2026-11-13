#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StoredPosition {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

pub trait PlayerStore {
    fn load(&self, name: &str) -> Option<StoredPosition>;
    fn save(&self, name: &str, position: StoredPosition);
}
