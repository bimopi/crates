//! Anfitrión de prueba: ejecuta comandos sin red y guarda lo que mandan.

use std::sync::{Mutex, PoisonError};

use mc_commands::domain::coordinates::SourcePose;
use mc_commands::domain::text::Text;
use mc_commands::ports::CommandSource;

use super::{perform, CommandHost, LegacyCommand, SourceInfo, SourceKind};
use crate::application::hub::{PlayerInfo, PlayerOrder, ServerConfig, ServerHub};
use crate::domain::{ClientboundPacket, ItemStack, PlayerSnapshot, Uuid, WorldState};
use mc_commands::domain::error::CommandResult;

pub struct FakeHost {
    pub source: SourceInfo,
    pub hub: ServerHub,
    pub world: Mutex<WorldState>,
    pub players: Vec<PlayerSnapshot>,
    pub feedback: Vec<Text>,
    pub broadcasts: Vec<ClientboundPacket>,
    pub sent: Vec<(i32, ClientboundPacket)>,
    pub self_orders: Vec<PlayerOrder>,
    pub next_entity: std::sync::atomic::AtomicI32,
}

pub fn snapshot(entity_id: i32, name: &str, x: f64, z: f64) -> PlayerSnapshot {
    PlayerSnapshot {
        entity_id,
        uuid: Uuid::from_u128(entity_id as u128),
        name: name.to_owned(),
        x,
        y: 64.0,
        z,
        yaw: 0.0,
        pitch: 0.0,
        on_ground: true,
        tracking_epoch: Some(0),
        held: ItemStack::empty(),
        offhand: ItemStack::empty(),
        armor: [ItemStack::empty(); 4],
    }
}

impl FakeHost {
    /// Un jugador `Steve` (id 1) de nivel `level`, solo en un mundo plano.
    pub fn player(level: u8) -> Self {
        let hub = ServerHub::new(ServerConfig::default());
        let mut host = Self {
            source: SourceInfo {
                kind: SourceKind::Player,
                name: "Steve".to_owned(),
                display: Text::literal("Steve"),
                entity_id: Some(1),
                uuid: Some(Uuid::from_u128(1)),
                pose: SourcePose {
                    x: 0.5,
                    y: 64.0,
                    z: 0.5,
                    yaw: 0.0,
                    pitch: 0.0,
                },
                level,
            },
            hub,
            world: Mutex::new(WorldState::flat()),
            players: Vec::new(),
            feedback: Vec::new(),
            broadcasts: Vec::new(),
            sent: Vec::new(),
            self_orders: Vec::new(),
            next_entity: std::sync::atomic::AtomicI32::new(1000),
        };
        host.add_player(snapshot(1, "Steve", 0.5, 0.5));
        host
    }

    pub fn console() -> Self {
        let mut host = Self::player(4);
        host.source = SourceInfo::console(SourceKind::Console);
        host.players.clear();
        host.hub.leave(1);
        host
    }

    /// Da de alta a un jugador; devuelve su buzón.
    pub fn add_player(&mut self, player: PlayerSnapshot) -> std::sync::mpsc::Receiver<PlayerOrder> {
        let inbox = self.hub.join(PlayerInfo {
            entity_id: player.entity_id,
            uuid: player.uuid,
            name: player.name.clone(),
            game_mode: 0,
            latency: 0,
            address: Some("127.0.0.1".to_owned()),
            subscription: player.entity_id as u64,
            xp_level: 0,
            xp_points: 0,
        });
        self.players.push(player);
        inbox
    }

    pub fn run(&mut self, line: &str) -> Option<i32> {
        perform(self, line)
    }

    pub fn last_feedback(&self) -> String {
        self.feedback.last().map(Text::plain).unwrap_or_default()
    }
}

impl CommandSource for FakeHost {
    fn permission_level(&self) -> u8 {
        self.source.level
    }

    fn player_names(&self) -> Vec<String> {
        self.players
            .iter()
            .map(|player| player.name.clone())
            .collect()
    }
}

impl CommandHost for FakeHost {
    fn source(&self) -> &SourceInfo {
        &self.source
    }

    fn hub(&self) -> &ServerHub {
        &self.hub
    }

    fn world(&self) -> &Mutex<WorldState> {
        &self.world
    }

    fn online(&self) -> Vec<PlayerSnapshot> {
        self.players.clone()
    }

    fn feedback(&mut self, text: Text) {
        self.feedback.push(text);
    }

    fn broadcast(&mut self, packet: &ClientboundPacket) {
        self.broadcasts.push(packet.clone());
    }

    fn send_to(&mut self, entity_id: i32, packet: &ClientboundPacket) {
        self.sent.push((entity_id, packet.clone()));
    }

    fn apply_order(&mut self, order: PlayerOrder) {
        if let PlayerOrder::SetGameMode(mode) = &order {
            let id = self.source.entity_id.unwrap_or_default();
            self.hub.update_player(id, |info| info.game_mode = *mode);
        }
        if let PlayerOrder::Clear { reply, .. } = &order {
            let _ = reply.try_send(3);
        }
        self.self_orders.push(order);
    }

    fn chat_type(&self, _name: &str) -> i32 {
        0
    }

    fn allocate_entity_id(&self) -> i32 {
        self.next_entity
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    fn legacy(&mut self, _command: LegacyCommand) -> CommandResult {
        Ok(1)
    }
}

/// Para que el candado del mundo no quede envenenado si una prueba falla a medias.
pub fn world_time(host: &FakeHost) -> i64 {
    host.world
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .time()
}
