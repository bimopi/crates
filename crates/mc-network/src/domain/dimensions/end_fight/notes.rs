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
    /// `EndCrystal.DATA_BEAM_TARGET` (índice 8) y `DATA_SHOW_BOTTOM` (índice 9).
    Crystal {
        show_bottom: bool,
        beam: Option<BlockCoord>,
    },
}

/// Fases del ritual de re-invocación (`DragonRespawnStage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RespawnStage {
    Start,
    Preparing,
    Pillars,
    Summoning,
}

/// Destino guardado de una puerta del End (`TheEndGatewayBlockEntity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GatewayConfig {
    pub exit: BlockCoord,
    pub exact: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndData {
    pub entity_id: i32,
    pub datum: EndDatum,
}

/// Empuje directo sobre un jugador (alas del dragón).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndPush {
    pub player_id: i32,
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
}

/// Nube de aliento. El daño lo aplica el servidor; el cliente pinta el radio.
#[derive(Debug, Clone)]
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
    victims: Vec<(i32, i32)>,
}
