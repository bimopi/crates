use crate::domain::dimensions::respawn::RespawnPoint;
use crate::domain::dimensions::Dimension;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StoredPosition {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

/// Lo que se guarda de un jugador: posición, modo, vida y hambre e inventario.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredPlayer {
    pub position: StoredPosition,
    /// 0 supervivencia, 1 creativo.
    pub mode: i32,
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    /// Casillas del menú con objeto: (casilla, id de objeto, cantidad).
    pub items: Vec<(usize, i32, i32)>,
    /// Dimensión en la que está el jugador.
    pub dimension: Dimension,
    /// Cama o ancla donde reaparece, si fijó una.
    pub respawn: Option<RespawnPoint>,
    /// Componentes de las casillas que los tienen (nombre, encantamientos, daño...),
    /// en el formato de texto de `domain::components::text_format`.
    pub item_components: Vec<(usize, String)>,
    /// Si ya vio los créditos al cruzar el portal de salida del End (`seenCredits`).
    pub seen_credits: bool,
}

pub trait PlayerStore {
    fn load(&self, name: &str) -> Option<StoredPlayer>;
    fn save(&self, name: &str, player: StoredPlayer);
}
