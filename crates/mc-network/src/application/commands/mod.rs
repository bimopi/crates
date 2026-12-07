//! Comandos de vanilla sobre el motor de `mc-commands`.
//!
//! Cada comando es una función `fn(&mut Host, &CommandContext)` que solo conoce
//! `CommandHost`: así el mismo árbol sirve para un jugador (la sesión), la consola y
//! RCON. Lo que afecta a otro jugador viaja como `PlayerOrder` por el `ServerHub` y lo
//! aplica su propia sesión.

mod admin;

use std::sync::{Mutex, PoisonError};

use mc_commands::application::{CommandContext, CommandDispatcher};
use mc_commands::domain::arguments::ArgValue;
use mc_commands::domain::coordinates::SourcePose;
use mc_commands::domain::error::{CommandError, CommandResult};
use mc_commands::domain::selector::{Candidate, EntitySelector, SelectorOrigin};
use mc_commands::domain::text::{Text, NAMED_COLORS};
use mc_commands::ports::CommandSource;

use crate::application::hub::{uuid_value, PlayerOrder, ServerHub};
use crate::domain::server_packets::ServerPacket;
use crate::domain::{ClientboundPacket, PlayerSnapshot, Uuid, WorldState};

pub use blocks::{apply_block_changes, section_packets, BlockChangeSummary};
pub use bossbar::add_operation as bossbar_add;
pub use player::{mode_text, stacks_for, LegacyCommand};
pub use scores::change_packet as scoreboard_packet;
mod blocks;
mod bossbar;
mod chat;
mod hooks;
mod player;
mod scores;
mod world;

/// Niveles de permiso de `Commands` (`LEVEL_ALL`... `LEVEL_OWNERS`).
pub const LEVEL_ALL: u8 = 0;
pub const LEVEL_MODERATORS: u8 = 1;
pub const LEVEL_GAMEMASTERS: u8 = 2;
pub const LEVEL_ADMINS: u8 = 3;
pub const LEVEL_OWNERS: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Player,
    Console,
    Rcon,
}

/// Quién ejecuta (`CommandSourceStack` reducido).
#[derive(Debug, Clone, PartialEq)]
pub struct SourceInfo {
    pub kind: SourceKind,
    pub name: String,
    pub display: Text,
    pub entity_id: Option<i32>,
    pub uuid: Option<Uuid>,
    pub pose: SourcePose,
    pub level: u8,
}

impl SourceInfo {
    /// La consola del servidor: nivel 4, en el origen, sin entidad.
    pub fn console(kind: SourceKind) -> Self {
        let name = match kind {
            SourceKind::Rcon => "Rcon",
            _ => "Server",
        };
        Self {
            kind,
            name: name.to_owned(),
            display: Text::literal(name),
            entity_id: None,
            uuid: None,
            pose: SourcePose::default(),
            level: LEVEL_OWNERS,
        }
    }
}

/// Lo que un comando puede hacer con quien lo ejecuta y con el servidor.
pub trait CommandHost: CommandSource {
    fn source(&self) -> &SourceInfo;
    fn hub(&self) -> &ServerHub;
    fn world(&self) -> &Mutex<WorldState>;
    /// Todas las dimensiones cargadas (para `/gamerule` y `/difficulty`, que son globales).
    fn all_worlds(&self) -> Vec<&Mutex<WorldState>> {
        vec![self.world()]
    }
    /// El overworld (donde corren el reloj y el clima para `/time` y `/weather`).
    fn overworld(&self) -> &Mutex<WorldState> {
        self.world()
    }
    /// Jugadores dentro del mundo, con su posición.
    fn online(&self) -> Vec<PlayerSnapshot>;
    /// Manda un texto a quien ejecuta (su chat, la consola o la respuesta de RCON).
    fn feedback(&mut self, text: Text);
    /// Manda un paquete a todos los jugadores.
    fn broadcast(&mut self, packet: &ClientboundPacket);
    /// Manda un paquete a un jugador.
    fn send_to(&mut self, entity_id: i32, packet: &ClientboundPacket);
    /// Aplica una orden a quien ejecuta (solo si es un jugador).
    fn apply_order(&mut self, order: PlayerOrder);
    /// Índice de un tipo de chat (`minecraft:chat`...) en el registro sincronizado.
    fn chat_type(&self, name: &str) -> i32;
    fn allocate_entity_id(&self) -> i32;
    /// Comandos propios de este servidor que solo entiende la sesión de un jugador.
    fn legacy(&mut self, _command: LegacyCommand) -> CommandResult {
        Err(CommandError::translated(
            "permissions.requires.player",
            vec![],
        ))
    }
}

/// La forma de un comando para la sesión, la consola o RCON.
pub type Host<'h> = dyn CommandHost + 'h;

/// El árbol completo de comandos de vanilla de este servidor.
pub fn dispatcher<'h>() -> CommandDispatcher<Host<'h>> {
    let mut dispatcher = CommandDispatcher::new();
    chat::register(&mut dispatcher);
    player::register(&mut dispatcher);
    world::register(&mut dispatcher);
    admin::register(&mut dispatcher);
    scores::register(&mut dispatcher);
    bossbar::register(&mut dispatcher);
    hooks::register(&mut dispatcher);
    dispatcher
}

/// Ejecuta una línea (sin la barra) y manda los errores a quien la escribió, como
/// `Commands.performCommand`. Devuelve el resultado del comando.
pub fn perform(host: &mut Host<'_>, line: &str) -> Option<i32> {
    let line = line.strip_prefix('/').unwrap_or(line);
    let dispatcher = dispatcher();
    match dispatcher.execute(host, line) {
        Ok(result) => Some(result),
        Err(error) => {
            for text in error.feedback(line) {
                host.feedback(text);
            }
            None
        }
    }
}

/// `CommandSourceStack.sendSuccess`: a quien ejecuta (si las reglas lo permiten) y, con
/// `broadcast`, en gris y cursiva a los demás operadores (`chat.type.admin`).
pub fn success(host: &mut Host<'_>, message: Text, broadcast: bool) {
    let feedback_rule = host
        .world()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .game_rules()
        .bool("send_command_feedback");
    let source = host.source().clone();
    if source.kind != SourceKind::Player || feedback_rule {
        host.feedback(message.clone());
    }
    if !broadcast {
        return;
    }
    let to_ops = match source.kind {
        SourceKind::Player => feedback_rule,
        SourceKind::Console => host.hub().config.broadcast_console_to_ops,
        SourceKind::Rcon => host.hub().config.broadcast_rcon_to_ops,
    };
    let admin = Text::translatable(
        "chat.type.admin",
        vec![source.display.clone(), message.clone()],
    )
    .color("gray")
    .italic();
    if to_ops {
        let players = host.hub().players();
        for player in players {
            if Some(player.entity_id) == source.entity_id || !host.hub().is_op(player.uuid) {
                continue;
            }
            host.send_to(
                player.entity_id,
                &ClientboundPacket::Server(ServerPacket::SystemMessage {
                    message: admin.clone(),
                    overlay: false,
                }),
            );
        }
    }
    // Como `log_admin_commands`: lo que hace un jugador queda en la consola.
    let log_rule = host
        .world()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .game_rules()
        .bool("log_admin_commands");
    if source.kind == SourceKind::Player && log_rule {
        println!("[{}: {}]", source.name, message.plain());
    }
}

/// Aplica una orden a un jugador: a sí mismo directamente, a otro por su buzón.
pub fn order(host: &mut Host<'_>, entity_id: i32, order: PlayerOrder) {
    if host.source().entity_id == Some(entity_id) {
        host.apply_order(order);
    } else {
        host.hub().order(entity_id, order);
    }
}

/// Un objetivo resuelto de un selector.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub name: String,
    pub is_player: bool,
    pub entity_type: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

impl Target {
    pub fn position(&self) -> (f64, f64, f64) {
        (self.x, self.y, self.z)
    }
}

/// Nombre de un jugador con el formato de su equipo (`PlayerTeam.formatNameForTeam`),
/// y su nombre como texto a insertar con mayús-clic.
pub fn display_name(host: &Host<'_>, name: &str) -> Text {
    let mut text = Text::literal(name);
    text.style.insertion = Some(name.to_owned());
    let board = host.hub().scoreboard();
    if let Some(team) = board.team_of(name) {
        let mut formatted = Text::empty()
            .append(team.prefix.clone())
            .append(text)
            .append(team.suffix.clone());
        if let Some(color) = team.color {
            formatted = formatted.color(NAMED_COLORS[usize::from(color)]);
        }
        return formatted;
    }
    text
}

fn candidates(host: &Host<'_>, with_entities: bool) -> Vec<(Candidate, Target)> {
    let hub = host.hub();
    let board = hub.scoreboard();
    let mut out: Vec<(Candidate, Target)> = host
        .online()
        .into_iter()
        .map(|player| {
            let info = hub.player(player.entity_id);
            let candidate = Candidate {
                id: player.entity_id,
                uuid: uuid_value(player.uuid),
                name: player.name.clone(),
                entity_type: "minecraft:player".to_owned(),
                is_player: true,
                x: player.x,
                y: player.y,
                z: player.z,
                yaw: player.yaw,
                pitch: player.pitch,
                gamemode: Some(info.as_ref().map_or(0, |info| info.game_mode)),
                level: 0,
                tags: Vec::new(),
                team: board.team_of(&player.name).map(|team| team.name.clone()),
            };
            let target = Target {
                entity_id: player.entity_id,
                uuid: player.uuid,
                name: player.name,
                is_player: true,
                entity_type: "minecraft:player".to_owned(),
                x: player.x,
                y: player.y,
                z: player.z,
                yaw: player.yaw,
                pitch: player.pitch,
            };
            (candidate, target)
        })
        .collect();
    drop(board);
    if with_entities {
        let mobs = host
            .world()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mobs();
        for mob in mobs {
            let entity_type = format!("minecraft:{}", mob.kind.name());
            let uuid = mob.uuid();
            let name = mob.kind.name().to_owned();
            out.push((
                Candidate {
                    id: mob.entity_id,
                    uuid: uuid_value(uuid),
                    name: name.clone(),
                    entity_type: entity_type.clone(),
                    is_player: false,
                    x: mob.x,
                    y: mob.y,
                    z: mob.z,
                    yaw: mob.yaw,
                    pitch: 0.0,
                    gamemode: None,
                    level: 0,
                    tags: Vec::new(),
                    team: None,
                },
                Target {
                    entity_id: mob.entity_id,
                    uuid,
                    name,
                    is_player: false,
                    entity_type,
                    x: mob.x,
                    y: mob.y,
                    z: mob.z,
                    yaw: mob.yaw,
                    pitch: 0.0,
                },
            ));
        }
    }
    out
}
include!("origin_to_world_scoped.rs");
