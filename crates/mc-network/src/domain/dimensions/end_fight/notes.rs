// Avisos de un tic: la barra del jefe, la fase del modelo y el radio de una nube.

/// Barra rosa del dragón (`ClientboundBossEventPacket`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EndBoss {
    Add { entity_id: i32, progress: f32 },
    Progress { entity_id: i32, progress: f32 },
    Remove { entity_id: i32 },
}

/// Dato sincronizado que el cliente ya sabe dibujar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EndDatum {
    /// `EnderDragon.DATA_PHASE`, índice 16 (entidad, vivo, mob y luego el dragón).
    Phase(i32),
    /// Radio de `AreaEffectCloud` (índice 8) y, si `breath`, la partícula de aliento.
    Cloud { radius: f32, breath: bool },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndData {
    pub entity_id: i32,
    pub datum: EndDatum,
}

/// Nube de aliento. El daño lo aplica el servidor; el cliente pinta el radio.
#[derive(Debug, Clone, Copy)]
struct Cloud {
    id: i32,
    x: f64,
    y: f64,
    z: f64,
    radius: f32,
    grow: f32,
    age: i32,
    wait: i32,
    life: i32,
    amount: f32,
    next_hurt: i32,
}
