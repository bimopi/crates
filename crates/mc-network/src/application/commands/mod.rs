//! Comandos de vanilla sobre el motor de `mc-commands`.
//!
//! Cada comando es una función `fn(&mut Host, &CommandContext)` que solo conoce
//! `CommandHost`: así el mismo árbol sirve para un jugador (la sesión), la consola y
//! RCON. Lo que afecta a otro jugador viaja como `PlayerOrder` por el `ServerHub` y lo
//! aplica su propia sesión.

mod admin;
mod blocks;
mod bossbar;
mod chat;
mod hooks;
mod player;
mod scores;
mod world;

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

fn origin(host: &Host<'_>) -> SelectorOrigin {
    let source = host.source();
    SelectorOrigin {
        entity: source.entity_id,
        x: source.pose.x,
        y: source.pose.y,
        z: source.pose.z,
        seed: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |elapsed| elapsed.as_nanos() as u64),
    }
}

/// Resuelve un selector a entidades (jugadores y criaturas).
pub fn select(host: &Host<'_>, selector: &EntitySelector) -> Vec<Target> {
    let pool = candidates(host, selector.includes_entities);
    let candidates: Vec<Candidate> = pool
        .iter()
        .map(|(candidate, _)| candidate.clone())
        .collect();
    selector
        .select(&candidates, &origin(host))
        .into_iter()
        .map(|index| pool[index].1.clone())
        .collect()
}

/// `EntityArgument.getPlayers`: al menos un jugador o error.
pub fn players(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Vec<Target>, CommandError> {
    let selector = context.selector(name)?;
    let found: Vec<Target> = select(host, selector)
        .into_iter()
        .filter(|target| target.is_player)
        .collect();
    if found.is_empty() {
        return Err(CommandError::translated(
            "argument.entity.notfound.player",
            vec![],
        ));
    }
    Ok(found)
}

/// `EntityArgument.getPlayer`.
pub fn player(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Target, CommandError> {
    players(host, context, name).map(|mut found| found.remove(0))
}

/// `EntityArgument.getEntities`.
pub fn entities(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Vec<Target>, CommandError> {
    let selector = context.selector(name)?;
    let found = select(host, selector);
    if found.is_empty() {
        return Err(CommandError::translated(
            "argument.entity.notfound.entity",
            vec![],
        ));
    }
    Ok(found)
}

/// `EntityArgument.getEntity`.
pub fn entity(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Target, CommandError> {
    entities(host, context, name).map(|mut found| found.remove(0))
}

/// El jugador que ejecuta, si lo es (`CommandSourceStack.getPlayerOrException`).
pub fn source_player(host: &Host<'_>) -> Result<Target, CommandError> {
    let source = host.source();
    let Some(entity_id) = source.entity_id else {
        return Err(CommandError::translated(
            "permissions.requires.player",
            vec![],
        ));
    };
    Ok(Target {
        entity_id,
        uuid: source.uuid.unwrap_or(Uuid::from_u128(0)),
        name: source.name.clone(),
        is_player: true,
        entity_type: "minecraft:player".to_owned(),
        x: source.pose.x,
        y: source.pose.y,
        z: source.pose.z,
        yaw: source.pose.yaw,
        pitch: source.pose.pitch,
    })
}

/// Perfil (nombre y UUID) de un argumento `game_profile`: un selector de jugadores
/// conectados o un nombre, conectado o no (en modo offline el UUID sale del nombre).
pub fn profiles(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Vec<(String, Uuid)>, CommandError> {
    match context.get(name) {
        Some(ArgValue::Selector(selector)) => {
            let found: Vec<(String, Uuid)> = select(host, selector)
                .into_iter()
                .filter(|target| target.is_player)
                .map(|target| (target.name, target.uuid))
                .collect();
            if found.is_empty() {
                return Err(CommandError::translated("argument.player.unknown", vec![]));
            }
            Ok(found)
        }
        Some(ArgValue::String(player_name)) => {
            if let Some(info) = host.hub().player_by_name(player_name) {
                return Ok(vec![(info.name, info.uuid)]);
            }
            if !crate::domain::is_valid_player_name(player_name) {
                return Err(CommandError::translated("argument.player.unknown", vec![]));
            }
            Ok(vec![(player_name.clone(), offline_uuid(player_name))])
        }
        _ => Err(CommandError::translated("argument.player.unknown", vec![])),
    }
}

/// `UUIDUtil.createOfflinePlayerUUID`.
pub fn offline_uuid(name: &str) -> Uuid {
    let digest = md5::compute(format!("OfflinePlayer:{name}"));
    Uuid::name_based(digest.0)
}

/// Nombres para listar (`ComponentUtils.formatList`): "a, b y c" en el idioma del cliente.
pub fn name_list(names: &[String]) -> Text {
    let mut text = Text::empty();
    for (index, name) in names.iter().enumerate() {
        if index > 0 {
            text = text.append(Text::literal(", "));
        }
        text = text.append(Text::literal(name.clone()));
    }
    text
}

/// Texto de "uno" o "varios" objetivos, como hacen casi todos los comandos de vanilla:
/// `<base>.single` con el nombre o `<base>.multiple` con la cuenta.
pub fn single_or_multiple(base: &str, targets: &[Target], extra_before: Vec<Text>) -> Text {
    let mut args = extra_before;
    if targets.len() == 1 {
        args.push(Text::literal(targets[0].name.clone()));
        Text::translatable(format!("{base}.single"), args)
    } else {
        args.push(Text::literal(targets.len().to_string()));
        Text::translatable(format!("{base}.multiple"), args)
    }
}

/// Sugerencias de nombres conectados, para los nodos que piden al servidor.
pub fn online_names(host: &Host<'_>) -> Vec<String> {
    host.online()
        .into_iter()
        .map(|player| player.name)
        .collect()
}

/// Comprueba que el resultado de un comando cuente como éxito.
pub fn ok(count: usize) -> CommandResult {
    Ok(i32::try_from(count).unwrap_or(i32::MAX))
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;

/// ¿El paquete describe el mundo de una dimensión (bloques, luz, entidades)? Entonces
/// solo va a los jugadores de esa dimensión. Los demás (chat, lista, marcadores,
/// títulos, barras de jefe, hora, dificultad) van a todos los jugadores.
pub fn world_scoped(packet: &ClientboundPacket) -> bool {
    !matches!(
        packet,
        ClientboundPacket::Server(_)
            | ClientboundPacket::SystemChat { .. }
            | ClientboundPacket::PlayerInfoAdd { .. }
            | ClientboundPacket::PlayerInfoRemove { .. }
            | ClientboundPacket::SetTime { .. }
            | ClientboundPacket::ChangeDifficulty { .. }
    )
}
