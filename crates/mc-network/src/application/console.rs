//! La consola del servidor y RCON como fuente de comandos (`CommandSourceStack` del
//! servidor): nivel 4, sin entidad, en el origen. Lo que el comando responde se
//! recoge como texto para imprimirlo o devolverlo por RCON.

use std::sync::Mutex;

use mc_commands::domain::text::Text;
use mc_commands::ports::CommandSource;

use super::codec::{frame, packet};
use super::commands::{perform, CommandHost, SourceInfo, SourceKind};
use super::hub::{PlayerOrder, ServerHub};
use crate::domain::{ClientboundPacket, PlayerSnapshot, RegistryCatalog, WorldState};
use crate::ports::{Broadcaster, JsonEncoder, PlayerRegistry};

pub struct ConsoleHost<'a, B, D, E> {
    source: SourceInfo,
    hub: &'a ServerHub,
    world: &'a Mutex<WorldState>,
    extra_worlds: Vec<&'a Mutex<WorldState>>,
    players: &'a D,
    broadcaster: &'a B,
    /// Difusor de la dimensión de `world`: lo que describe ese mundo (bloques,
    /// entidades) va solo ahí. Sin él, todo va por `broadcaster`.
    world_broadcaster: Option<&'a dyn Broadcaster>,
    encoder: &'a E,
    catalog: &'a RegistryCatalog,
    output: Vec<Text>,
}

impl<'a, B, D, E> ConsoleHost<'a, B, D, E>
where
    B: Broadcaster,
    D: PlayerRegistry,
    E: JsonEncoder,
{
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        kind: SourceKind,
        hub: &'a ServerHub,
        world: &'a Mutex<WorldState>,
        players: &'a D,
        broadcaster: &'a B,
        encoder: &'a E,
        catalog: &'a RegistryCatalog,
    ) -> Self {
        Self {
            source: SourceInfo::console(kind),
            hub,
            world,
            extra_worlds: Vec::new(),
            players,
            broadcaster,
            world_broadcaster: None,
            encoder,
            catalog,
            output: Vec::new(),
        }
    }

    /// Lo que describe el mundo de la consola va solo a este difusor.
    pub fn with_world_broadcaster(mut self, world_broadcaster: &'a dyn Broadcaster) -> Self {
        self.world_broadcaster = Some(world_broadcaster);
        self
    }

    /// Otras dimensiones donde replicar reglas globales (`/gamerule`, `/difficulty`).
    pub fn with_extra_worlds(mut self, worlds: impl IntoIterator<Item = &'a Mutex<WorldState>>) -> Self {
        self.extra_worlds.extend(worlds);
        self
    }

    /// Ejecuta una línea y devuelve lo que respondió el comando, en texto plano.
    pub fn run(&mut self, line: &str) -> Vec<String> {
        self.output.clear();
        perform(self, line.trim());
        self.output.drain(..).map(|text| text.plain()).collect()
    }

    fn encode(&self, packet: &ClientboundPacket) -> Option<Vec<u8>> {
        packet::encode_clientbound(packet, self.encoder)
            .ok()
            .map(|payload| frame::encode(&payload))
    }
}

impl<B, D, E> CommandSource for ConsoleHost<'_, B, D, E>
where
    B: Broadcaster,
    D: PlayerRegistry,
    E: JsonEncoder,
{
    fn permission_level(&self) -> u8 {
        self.source.level
    }

    fn player_names(&self) -> Vec<String> {
        self.players
            .snapshot()
            .into_iter()
            .map(|player| player.name)
            .collect()
    }
}

impl<B, D, E> CommandHost for ConsoleHost<'_, B, D, E>
where
    B: Broadcaster,
    D: PlayerRegistry,
    E: JsonEncoder,
{
    fn source(&self) -> &SourceInfo {
        &self.source
    }

    fn hub(&self) -> &ServerHub {
        self.hub
    }

    fn world(&self) -> &Mutex<WorldState> {
        self.world
    }

    fn all_worlds(&self) -> Vec<&Mutex<WorldState>> {
        let mut worlds = Vec::with_capacity(1 + self.extra_worlds.len());
        worlds.push(self.world);
        worlds.extend(self.extra_worlds.iter().copied());
        worlds
    }

    fn online(&self) -> Vec<PlayerSnapshot> {
        self.players.snapshot()
    }

    fn feedback(&mut self, text: Text) {
        self.output.push(text);
    }

    fn broadcast(&mut self, packet: &ClientboundPacket) {
        if let Some(framed) = self.encode(packet) {
            match self.world_broadcaster {
                Some(local) if super::commands::world_scoped(packet) => local.broadcast(framed),
                _ => self.broadcaster.broadcast(framed),
            }
        }
    }

    fn send_to(&mut self, entity_id: i32, packet: &ClientboundPacket) {
        let Some(player) = self.hub.player(entity_id) else {
            return;
        };
        if let Some(framed) = self.encode(packet) {
            self.broadcaster.send_to(player.subscription, framed);
        }
    }

    fn apply_order(&mut self, _order: PlayerOrder) {}

    fn chat_type(&self, name: &str) -> i32 {
        self.catalog
            .registries
            .iter()
            .find(|registry| registry.key == "minecraft:chat_type")
            .and_then(|registry| registry.entry_ids.iter().position(|id| id == name))
            .map_or(0, |index| index as i32)
    }

    fn allocate_entity_id(&self) -> i32 {
        self.players.allocate_entity_id()
    }
}
