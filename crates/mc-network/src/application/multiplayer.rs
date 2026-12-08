//! Estado por conexión del servidor multijugador y las reglas que no tocan la red:
//! el ritmo de envío de chunks (`PlayerChunkSender`), el anti-trampas mínimo
//! (velocidad y alcance, como `ServerGamePacketListenerImpl`) y el freno del chat.

use std::collections::HashSet;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use mc_commands::domain::coordinates::SourcePose;
use mc_commands::domain::text::Text;

use crate::application::commands::{SourceInfo, SourceKind};
use crate::application::hub::PlayerOrder;
use crate::domain::BlockCoord;

/// Duración de un tic del servidor.
const TICK: Duration = Duration::from_millis(50);

// ---------------------------------------------------------------- chunks

/// Ritmo de envío de chunks (`PlayerChunkSender`): el cliente dice cuántos chunks por
/// tic quiere (`ChunkBatchReceived`) y no se manda un lote nuevo con demasiados sin
/// confirmar. Antes iban 64 por vuelta del bucle: tirones al entrar o al teletransportarse.
#[derive(Debug, Clone)]
pub struct ChunkPacer {
    desired_per_tick: f32,
    quota: f32,
    unacknowledged: u32,
    max_unacknowledged: u32,
    last_refill: Instant,
    /// Cuándo salió el lote más antiguo sin confirmar.
    oldest_unacknowledged: Option<Instant>,
}

pub const MIN_CHUNKS_PER_TICK: f32 = 0.01;
pub const MAX_CHUNKS_PER_TICK: f32 = 64.0;
const START_CHUNKS_PER_TICK: f32 = 9.0;
const MAX_UNACKNOWLEDGED_BATCHES: u32 = 10;
/// Un cliente que nunca confirma (una prueba, un bot) no deja de recibir para siempre:
/// pasado este tiempo el lote se da por recibido. Vanilla esperaría indefinidamente.
const ACK_PATIENCE: Duration = Duration::from_secs(10);

impl Default for ChunkPacer {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

impl ChunkPacer {
    pub fn new(now: Instant) -> Self {
        Self {
            desired_per_tick: START_CHUNKS_PER_TICK,
            // El primer lote sale al entrar, sin esperar un tic. Los siguientes solo
            // cuando de verdad pasó tiempo: una llamada extra en el mismo instante
            // no cuenta como otro tic.
            quota: START_CHUNKS_PER_TICK,
            unacknowledged: 0,
            max_unacknowledged: 1,
            last_refill: now,
            oldest_unacknowledged: None,
        }
    }

    /// Cuántos chunks se pueden mandar ahora en un lote (0 = esperar).
    pub fn allowance(&mut self, now: Instant) -> usize {
        if let Some(sent) = self.oldest_unacknowledged {
            if now.saturating_duration_since(sent) >= ACK_PATIENCE {
                self.acknowledged(self.desired_per_tick, now);
            }
        }
        // La cuota sube `desired` por cada tic real, como `sendNextChunks` una vez por tic.
        let ticks = now.saturating_duration_since(self.last_refill).as_millis() / TICK.as_millis();
        if ticks > 0 {
            self.last_refill += TICK * u32::try_from(ticks).unwrap_or(u32::MAX);
            if self.unacknowledged < self.max_unacknowledged {
                let max_batch = self.desired_per_tick.max(1.0);
                self.quota = (self.quota + self.desired_per_tick * ticks as f32).min(max_batch);
            }
        }
        if self.unacknowledged >= self.max_unacknowledged || self.quota < 1.0 {
            return 0;
        }
        self.quota.floor() as usize
    }

    /// Salió un lote de `count` chunks.
    pub fn sent(&mut self, count: usize, now: Instant) {
        if count == 0 {
            return;
        }
        self.unacknowledged += 1;
        self.quota -= count as f32;
        self.oldest_unacknowledged.get_or_insert(now);
    }

    /// `onChunkBatchReceivedByClient`.
    pub fn acknowledged(&mut self, desired: f32, now: Instant) {
        self.unacknowledged = self.unacknowledged.saturating_sub(1);
        self.desired_per_tick = if desired.is_nan() {
            MIN_CHUNKS_PER_TICK
        } else {
            desired.clamp(MIN_CHUNKS_PER_TICK, MAX_CHUNKS_PER_TICK)
        };
        if self.unacknowledged == 0 {
            self.quota = 1.0;
            self.oldest_unacknowledged = None;
        } else {
            self.oldest_unacknowledged = Some(now);
        }
        self.max_unacknowledged = MAX_UNACKNOWLEDGED_BATCHES;
    }

    pub fn desired_per_tick(&self) -> f32 {
        self.desired_per_tick
    }
}

// ---------------------------------------------------------------- anti-trampas

/// Alcance de interacción con bloques (`Attributes.BLOCK_INTERACTION_RANGE`): 4,5, y
/// 5 en creativo (el modificador de modo creativo suma 0,5).
pub const BLOCK_REACH: f64 = 4.5;
pub const CREATIVE_BLOCK_REACH: f64 = 5.0;
/// Alcance con entidades (`ENTITY_INTERACTION_RANGE`): 3, y 5 en creativo.
pub const ENTITY_REACH: f64 = 3.0;
pub const CREATIVE_ENTITY_REACH: f64 = 5.0;
/// Margen que da vanilla al comprobar el alcance de un paquete (`isWithinBlockInteractionRange(pos, 1.0)`).
pub const REACH_TOLERANCE: f64 = 1.0;
/// Altura de los ojos de pie.
pub const EYE_HEIGHT: f64 = 1.62;
/// `moved too quickly`: distancia al cuadrado por paquete (sin élitros).
pub const MAX_MOVED_SQUARED: f64 = 100.0;
/// `moved too quickly` con élitros (`ServerGamePacketListenerImpl`: 300.0).
pub const MAX_ELYTRA_MOVED_SQUARED: f64 = 300.0;

/// Distancia al cuadrado del punto `eye` a la caja de un bloque.
fn distance_to_box_squared(
    eye: (f64, f64, f64),
    min: (f64, f64, f64),
    max: (f64, f64, f64),
) -> f64 {
    let axis = |value: f64, low: f64, high: f64| {
        if value < low {
            low - value
        } else if value > high {
            value - high
        } else {
            0.0
        }
    };
    let dx = axis(eye.0, min.0, max.0);
    let dy = axis(eye.1, min.1, max.1);
    let dz = axis(eye.2, min.2, max.2);
    dx * dx + dy * dy + dz * dz
}

/// `Player.isWithinBlockInteractionRange`: desde los ojos hasta la caja del bloque.
pub fn within_block_reach(feet: (f64, f64, f64), block: BlockCoord, creative: bool) -> bool {
    let eye = (feet.0, feet.1 + EYE_HEIGHT, feet.2);
    let reach = if creative {
        CREATIVE_BLOCK_REACH
    } else {
        BLOCK_REACH
    } + REACH_TOLERANCE;
    let min = (f64::from(block.x), f64::from(block.y), f64::from(block.z));
    let max = (min.0 + 1.0, min.1 + 1.0, min.2 + 1.0);
    distance_to_box_squared(eye, min, max) < reach * reach
}

/// `Player.isWithinEntityInteractionRange` contra una entidad de `width` × `height`.
/// Para el sistema de combate: el golpe solo vale dentro de este alcance.
pub fn within_entity_reach(
    feet: (f64, f64, f64),
    target: (f64, f64, f64),
    width: f64,
    height: f64,
    creative: bool,
) -> bool {
    let eye = (feet.0, feet.1 + EYE_HEIGHT, feet.2);
    let reach = if creative {
        CREATIVE_ENTITY_REACH
    } else {
        ENTITY_REACH
    } + REACH_TOLERANCE * 3.0;
    let half = width / 2.0;
    let min = (target.0 - half, target.1, target.2 - half);
    let max = (target.0 + half, target.1 + height, target.2 + half);
    distance_to_box_squared(eye, min, max) < reach * reach
}

/// Comprobación de velocidad de `handleMovePlayer`: más de 10 bloques en un paquete
/// es "moved too quickly". Los paquetes atrasados de varios tics se toleran hasta 5.
#[derive(Debug, Clone, Default)]
pub struct MovementGuard {
    last_accepted: Option<Instant>,
    /// Cuántas veces se corrigió al jugador (para el registro).
    pub corrections: u32,
}

impl MovementGuard {
    /// ¿Se acepta pasar de `from` a `to`? `now` permite repartir la distancia entre los
    /// tics que pasaron desde el último movimiento (como `deltaPackets`, hasta 5).
    pub fn accept(&mut self, from: (f64, f64, f64), to: (f64, f64, f64), now: Instant) -> bool {
        self.accept_within(from, to, now, MAX_MOVED_SQUARED)
    }

    pub fn accept_within(
        &mut self,
        from: (f64, f64, f64),
        to: (f64, f64, f64),
        now: Instant,
        max_moved_squared: f64,
    ) -> bool {
        let moved = (to.0 - from.0).powi(2) + (to.1 - from.1).powi(2) + (to.2 - from.2).powi(2);
        let ticks = self
            .last_accepted
            .map_or(1, |at| {
                (now.duration_since(at).as_millis() / TICK.as_millis()) as u32
            })
            .clamp(1, 5);
        if moved > max_moved_squared * f64::from(ticks) {
            self.corrections += 1;
            return false;
        }
        self.last_accepted = Some(now);
        true
    }

    /// Tras un teletransporte del servidor se empieza de cero.
    pub fn reset(&mut self) {
        self.last_accepted = None;
    }
}

/// Freno del chat (`chatSpamThrottle`): cada mensaje suma 20 y cada tic resta 1; quien
/// pasa de 200 sale con `disconnect.spam`. Los operadores no tienen freno.
#[derive(Debug, Clone)]
pub struct ChatThrottle {
    level: i32,
    updated: Instant,
}

const CHAT_SPAM_STEP: i32 = 20;
const CHAT_SPAM_LIMIT: i32 = 200;

impl Default for ChatThrottle {
    fn default() -> Self {
        Self {
            level: 0,
            updated: Instant::now(),
        }
    }
}

impl ChatThrottle {
    /// Cuenta un mensaje. Falso si hay que expulsar.
    pub fn note(&mut self, now: Instant) -> bool {
        let ticks = (now.duration_since(self.updated).as_millis() / TICK.as_millis()) as i32;
        if ticks > 0 {
            self.level = (self.level - ticks).max(0);
            self.updated = now;
        }
        self.level += CHAT_SPAM_STEP;
        self.level <= CHAT_SPAM_LIMIT
    }
}

/// Nombres de canal en la carga de `minecraft:register` / `unregister` (separados por NUL).
pub fn plugin_channel_list(data: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(data)
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// ¿Tiene el texto caracteres que vanilla no deja en el chat (`StringUtil.isAllowedChatCharacter`)?
pub fn has_illegal_chat_characters(message: &str) -> bool {
    message
        .chars()
        .any(|c| c == '\u{a7}' || c < ' ' || c == '\u{7f}')
}

// ---------------------------------------------------------------- estado por sesión

/// Lo que una sesión necesita además de lo que ya tenía: modo de juego completo,
/// buzón de órdenes, ritmo de chunks, anti-trampas, latencia y marca del cliente.
pub struct SessionExtras {
    /// 0 supervivencia, 1 creativo, 2 aventura, 3 espectador.
    pub game_mode: u8,
    pub orders: Option<Receiver<PlayerOrder>>,
    pub pacer: ChunkPacer,
    pub movement: MovementGuard,
    pub chat: ChatThrottle,
    /// Latencia suavizada como vanilla: (3·anterior + nueva) / 4.
    pub latency: i32,
    pub brand: Option<String>,
    /// Canales que el cliente registró (`minecraft:register`).
    pub channels: HashSet<String>,
    /// Si la sesión debe cerrarse (expulsión) y por qué.
    pub kicked: Option<Text>,
    pub source: SourceInfo,
    /// Último nivel de permiso enviado al cliente (para reenviar comandos al cambiar).
    pub sent_level: Option<u8>,
}

impl Default for SessionExtras {
    fn default() -> Self {
        Self {
            game_mode: 1,
            orders: None,
            pacer: ChunkPacer::default(),
            movement: MovementGuard::default(),
            chat: ChatThrottle::default(),
            latency: 0,
            brand: None,
            channels: HashSet::new(),
            kicked: None,
            source: SourceInfo {
                kind: SourceKind::Player,
                name: String::new(),
                display: Text::empty(),
                entity_id: None,
                uuid: None,
                pose: SourcePose::default(),
                level: 0,
            },
            sent_level: None,
        }
    }
}

impl SessionExtras {
    pub fn note_latency(&mut self, round_trip: Duration) {
        let measured = i32::try_from(round_trip.as_millis()).unwrap_or(i32::MAX);
        self.latency = (self.latency * 3 + measured) / 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pacer_starts_with_one_batch_and_follows_the_client() {
        let start = Instant::now();
        let mut pacer = ChunkPacer::new(start);
        let first = pacer.allowance(start);
        assert_eq!(first, 9);
        pacer.sent(first, start);
        // Sin confirmar no sale otro lote.
        assert_eq!(pacer.allowance(start + TICK), 0);
        pacer.acknowledged(20.0, start + TICK);
        assert_eq!(pacer.allowance(start + TICK * 2), 20);
        // Ahora caben hasta 10 lotes sin confirmar.
        for step in 0..9 {
            let now = start + TICK * (3 + step);
            let allowed = pacer.allowance(now);
            assert!(allowed > 0, "lote {step}");
            pacer.sent(allowed, now);
        }
        pacer.sent(1, start + TICK * 12);
        assert_eq!(pacer.allowance(start + TICK * 13), 0);
        // Un cliente que pide un ritmo absurdo queda acotado.
        pacer.acknowledged(f32::NAN, start + TICK * 14);
        assert_eq!(pacer.desired_per_tick(), MIN_CHUNKS_PER_TICK);
    }

    #[test]
    fn an_instant_ack_does_not_open_another_full_batch() {
        let start = Instant::now();
        let mut pacer = ChunkPacer::new(start);
        let first = pacer.allowance(start);
        assert_eq!(first, 9);
        pacer.sent(first, start);
        pacer.acknowledged(64.0, start);
        // El cliente contestó en el mismo instante: solo queda la cuota de 1 de vanilla,
        // no otros 64 chunks.
        assert_eq!(pacer.allowance(start), 1);
        pacer.sent(1, start);
        assert_eq!(pacer.allowance(start), 0);
    }

    #[test]
    fn a_client_that_never_acknowledges_is_not_starved() {
        let start = Instant::now();
        let mut pacer = ChunkPacer::new(start);
        let first = pacer.allowance(start);
        pacer.sent(first, start);
        assert_eq!(pacer.allowance(start + Duration::from_secs(1)), 0);
        assert!(pacer.allowance(start + ACK_PATIENCE + TICK) > 0);
    }

    #[test]
    fn reach_uses_the_eyes_and_the_block_box() {
        let feet = (0.5, 64.0, 0.5);
        assert!(within_block_reach(feet, BlockCoord::new(4, 65, 0), false));
        assert!(!within_block_reach(feet, BlockCoord::new(7, 65, 0), false));
        assert!(within_block_reach(feet, BlockCoord::new(6, 65, 0), true));
        assert!(within_entity_reach(feet, (3.5, 64.0, 0.5), 0.6, 1.8, false));
        assert!(!within_entity_reach(
            feet,
            (9.5, 64.0, 0.5),
            0.6,
            1.8,
            false
        ));
    }

    #[test]
    fn moving_too_quickly_is_rejected_but_late_packets_are_tolerated() {
        let start = Instant::now();
        let mut guard = MovementGuard::default();
        assert!(guard.accept((0.0, 64.0, 0.0), (5.0, 64.0, 0.0), start));
        assert!(!guard.accept((5.0, 64.0, 0.0), (25.0, 64.0, 0.0), start + TICK));
        assert_eq!(guard.corrections, 1);
        // Tras cuatro tics sin paquetes, 18 bloques (324 < 400) todavía valen.
        assert!(guard.accept((5.0, 64.0, 0.0), (23.0, 64.0, 0.0), start + TICK * 5));
    }

    #[test]
    fn the_chat_throttle_kicks_spammers() {
        let start = Instant::now();
        let mut throttle = ChatThrottle::default();
        for _ in 0..10 {
            assert!(throttle.note(start));
        }
        assert!(!throttle.note(start));
        let mut calm = ChatThrottle::default();
        for second in 0..30 {
            assert!(calm.note(start + Duration::from_secs(second)));
        }
        assert!(has_illegal_chat_characters("hola \u{a7}cmundo"));
        assert!(!has_illegal_chat_characters("hola ñandú 😀"));
    }
}
