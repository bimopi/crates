//! Hechos del juego que un plugin puede ver. El mismo punto lo escucha un plugin
//! de Paper y un mod de Fabric: no comparten clases, comparten el momento.
//!
//! Sin oyentes, `listeners` vale cero y la sesión no construye el evento. Las
//! implementaciones vacías no hacen nada, igual que `CommandHooks`.

/// Qué hecho es. El orden es el índice del contador de oyentes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum EventKind {
    Join = 0,
    Quit = 1,
    BlockBreak = 2,
    BlockPlace = 3,
    Chat = 4,
    Command = 5,
    Damage = 6,
    PluginMessage = 7,
}

/// Cuántos tipos hay. `EventKind` cabe en este rango.
pub const EVENT_KIND_COUNT: usize = 8;

/// El jugador que provoca el hecho, con lo justo para nombrarlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerActor {
    pub entity_id: i32,
    pub name: String,
    pub uuid: [u8; 16],
}

/// Romper o colocar un bloque. `cancelled` impide el cambio.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockChange {
    pub player: PlayerActor,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// Estado que se rompe, o el que se va a colocar.
    pub state: i32,
    pub cancelled: bool,
}

/// Chat o comando, antes del freno de spam y de Brigadier.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatLine {
    pub player: PlayerActor,
    /// El comando incluye la barra inicial.
    pub message: String,
    pub cancelled: bool,
}

/// Golpe, antes de armadura y protección. `amount` ya incluye Filo.
#[derive(Debug, Clone, PartialEq)]
pub struct DamageHit {
    pub victim: i32,
    pub attacker: Option<i32>,
    pub amount: f32,
    pub cancelled: bool,
}

/// Carga de un canal que el cliente registró (`minecraft:register`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginMessage {
    pub player: PlayerActor,
    pub channel: String,
    pub data: Vec<u8>,
}

/// Puerto del bus. Cada método es un no-op y `listeners` vale cero.
pub trait GameEvents: Send + Sync {
    fn listeners(&self, _kind: EventKind) -> usize {
        0
    }

    fn player_join(&self, _player: &PlayerActor) {}

    fn player_quit(&self, _player: &PlayerActor) {}

    fn block_break(&self, _event: &mut BlockChange) {}

    fn block_place(&self, _event: &mut BlockChange) {}

    fn chat(&self, _event: &mut ChatLine) {}

    fn command(&self, _event: &mut ChatLine) {}

    fn damage(&self, _event: &mut DamageHit) {}

    fn plugin_message(&self, _event: &PluginMessage) {}
}

/// Bus vacío: el servidor sin plugins usa este.
pub struct NoGameEvents;

impl GameEvents for NoGameEvents {}

/// El que ve una sesión que no enchufó otro bus.
pub static NO_GAME_EVENTS: NoGameEvents = NoGameEvents;
