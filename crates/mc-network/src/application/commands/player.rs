//! Comandos sobre jugadores y entidades: `/gamemode`, `/defaultgamemode`, `/teleport`
//! (`/tp`), `/give`, `/clear` y `/kill`, más los propios de este servidor (`/spawn`,
//! `/block`, `/egg`, `/mobs`).

use std::sync::mpsc::sync_channel;
use std::sync::PoisonError;
use std::time::Duration;

use mc_commands::application::{argument, literal, CommandContext, CommandDispatcher};
use mc_commands::domain::arguments::{ArgValue, ArgumentType};
use mc_commands::domain::coordinates::SourcePose;
use mc_commands::domain::error::{CommandError, CommandResult};
use mc_commands::domain::selector::GAMEMODE_NAMES;
use mc_commands::domain::text::Text;

use super::{
    display_name, entities, entity, ok, order, players, single_or_multiple, source_player, success,
    Host, Target, LEVEL_ALL, LEVEL_GAMEMASTERS,
};
use crate::application::hub::PlayerOrder;
use crate::domain::{ClientboundPacket, ItemStack};

/// Orden propia de este servidor que solo entiende la sesión del jugador.
#[derive(Debug, Clone, PartialEq)]
pub enum LegacyCommand {
    Spawn,
    Block(String),
    Egg(String),
    Mobs { clear: bool },
}

/// Pila máxima por defecto; `/give` no deja dar más de 100 pilas (`GiveCommand.MAX_ALLOWED_ITEMSTACKS`).
const MAX_STACK: i32 = 64;
const MAX_ALLOWED_ITEMSTACKS: i32 = 100;
/// Límite horizontal del mundo para `/teleport` (`Level.MAX_LEVEL_SIZE`).
const MAX_LEVEL_SIZE: f64 = 30_000_000.0;
/// Cuánto se espera a la sesión de otro jugador que cuenta sus objetos (`/clear`).
const CLEAR_REPLY_TIMEOUT: Duration = Duration::from_secs(1);

pub(super) fn register<'h>(dispatcher: &mut CommandDispatcher<Host<'h>>) {
    dispatcher.register(
        literal("gamemode").requires(LEVEL_GAMEMASTERS).then(
            argument("gamemode", ArgumentType::GameMode)
                .executes(gamemode_self)
                .then(argument("target", ArgumentType::players()).executes(gamemode_others)),
        ),
    );
    dispatcher.register(
        literal("defaultgamemode")
            .requires(LEVEL_GAMEMASTERS)
            .then(argument("gamemode", ArgumentType::GameMode).executes(default_gamemode)),
    );
    dispatcher.register(
        literal("teleport")
            .requires(LEVEL_GAMEMASTERS)
            .then(argument("location", ArgumentType::Vec3).executes(teleport_self_to_location))
            .then(argument("destination", ArgumentType::entity()).executes(teleport_self_to_entity))
            .then(
                argument("targets", ArgumentType::entities())
                    .then(
                        argument("location", ArgumentType::Vec3)
                            .executes(teleport_to_location)
                            .then(
                                argument("rotation", ArgumentType::Rotation)
                                    .executes(teleport_to_location),
                            )
                            .then(
                                literal("facing")
                                    .then(
                                        argument("facingLocation", ArgumentType::Vec3)
                                            .executes(teleport_to_location),
                                    )
                                    .then(
                                        literal("entity").then(
                                            argument("facingEntity", ArgumentType::entity())
                                                .executes(teleport_to_location)
                                                .then(
                                                    literal("eyes").executes(teleport_to_location),
                                                )
                                                .then(
                                                    literal("feet").executes(teleport_to_location),
                                                ),
                                        ),
                                    ),
                            ),
                    )
                    .then(
                        argument("destination", ArgumentType::entity())
                            .executes(teleport_to_entity),
                    ),
            ),
    );
    dispatcher.register(
        literal("tp")
            .requires(LEVEL_GAMEMASTERS)
            .redirect(&["teleport"]),
    );
    dispatcher.register(
        literal("give").requires(LEVEL_GAMEMASTERS).then(
            argument("targets", ArgumentType::players()).then(
                argument("item", ArgumentType::ItemStack)
                    .executes(give)
                    .then(argument("count", ArgumentType::integer_min(1)).executes(give)),
            ),
        ),
    );
    dispatcher.register(
        literal("clear")
            .requires(LEVEL_GAMEMASTERS)
            .executes(clear)
            .then(
                argument("targets", ArgumentType::players())
                    .executes(clear)
                    .then(
                        argument("item", ArgumentType::ItemPredicate)
                            .executes(clear)
                            .then(
                                argument("maxCount", ArgumentType::integer_min(0)).executes(clear),
                            ),
                    ),
            ),
    );
    dispatcher.register(
        literal("kill")
            .requires(LEVEL_GAMEMASTERS)
            .executes(kill_self)
            .then(argument("targets", ArgumentType::entities()).executes(kill)),
    );
    // Propios de este servidor (no existen en vanilla).
    dispatcher.register(literal("spawn").requires(LEVEL_ALL).executes(spawn));
    dispatcher.register(
        literal("block")
            .requires(LEVEL_GAMEMASTERS)
            .then(argument("name", ArgumentType::word()).executes(block)),
    );
    dispatcher.register(
        literal("egg")
            .requires(LEVEL_GAMEMASTERS)
            .then(argument("kind", ArgumentType::word()).executes(egg)),
    );
    dispatcher.register(
        literal("mobs")
            .requires(LEVEL_GAMEMASTERS)
            .executes(mobs)
            .then(literal("clear").executes(mobs_clear)),
    );
}

/// `gameMode.survival`... como texto traducible.
pub fn mode_text(mode: u8) -> Text {
    let name = GAMEMODE_NAMES
        .get(usize::from(mode))
        .copied()
        .unwrap_or("survival");
    Text::key(format!("gameMode.{name}"))
}

fn set_modes(host: &mut Host<'_>, mode: u8, targets: Vec<Target>) -> CommandResult {
    let mut changed = 0;
    for target in &targets {
        let current = host
            .hub()
            .player(target.entity_id)
            .map(|info| info.game_mode);
        if current == Some(mode) {
            continue;
        }
        order(host, target.entity_id, PlayerOrder::SetGameMode(mode));
        changed += 1;
        let is_self = host.source().entity_id == Some(target.entity_id);
        if is_self {
            success(
                host,
                Text::translatable("commands.gamemode.success.self", vec![mode_text(mode)]),
                true,
            );
        } else {
            let feedback = host
                .world()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .game_rules()
                .bool("send_command_feedback");
            if feedback {
                order(
                    host,
                    target.entity_id,
                    PlayerOrder::Message(Text::translatable(
                        "gameMode.changed",
                        vec![mode_text(mode)],
                    )),
                );
            }
            let name = display_name(host, &target.name);
            success(
                host,
                Text::translatable(
                    "commands.gamemode.success.other",
                    vec![name, mode_text(mode)],
                ),
                true,
            );
        }
    }
    Ok(changed)
}

fn gamemode_self(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let mode = context.gamemode("gamemode")?;
    let target = source_player(host)?;
    set_modes(host, mode, vec![target])
}

fn gamemode_others(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let mode = context.gamemode("gamemode")?;
    let targets = players(host, context, "target")?;
    set_modes(host, mode, targets)
}

fn default_gamemode(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let mode = context.gamemode("gamemode")?;
    host.hub().set_default_game_mode(mode);
    success(
        host,
        Text::translatable("commands.defaultgamemode.success", vec![mode_text(mode)]),
        true,
    );
    Ok(0)
}

fn format_double(value: f64) -> Text {
    Text::literal(format!("{value:.6}"))
}

fn valid_position(x: f64, y: f64, z: f64) -> bool {
    x.abs() < MAX_LEVEL_SIZE
        && z.abs() < MAX_LEVEL_SIZE
        && y.abs() < 20_000_000.0
        && x.is_finite()
        && y.is_finite()
        && z.is_finite()
}

/// Mira desde `from` hacia `to` (`Entity.lookAt`).
fn look_at(from: (f64, f64, f64), to: (f64, f64, f64)) -> (f32, f32) {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let dz = to.2 - from.2;
    let horizontal = (dx * dx + dz * dz).sqrt();
    let pitch = -(dy.atan2(horizontal).to_degrees());
    let yaw = dz.atan2(dx).to_degrees() - 90.0;
    (yaw as f32, pitch as f32)
}

fn move_target(host: &mut Host<'_>, target: &Target, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
    if target.is_player {
        order(
            host,
            target.entity_id,
            PlayerOrder::Teleport {
                x,
                y,
                z,
                yaw,
                pitch,
            },
        );
    } else {
        let moved = host
            .world()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .teleport_mob(target.entity_id, x, y, z, yaw);
        if moved {
            host.broadcast(&ClientboundPacket::TeleportEntity {
                entity_id: target.entity_id,
                x,
                y,
                z,
                yaw,
                pitch,
            });
        }
    }
}

fn teleport_many(
    host: &mut Host<'_>,
    targets: &[Target],
    position: (f64, f64, f64),
    rotation: impl Fn(&Target) -> (f32, f32),
) -> CommandResult {
    let (x, y, z) = position;
    if !valid_position(x, y, z) {
        return Err(CommandError::translated(
            "commands.teleport.invalidPosition",
            vec![],
        ));
    }
    for target in targets {
        let (yaw, pitch) = rotation(target);
        move_target(host, target, x, y, z, yaw, pitch.clamp(-90.0, 90.0));
    }
    let message = if targets.len() == 1 {
        let name = display_name(host, &targets[0].name);
        Text::translatable(
            "commands.teleport.success.location.single",
            vec![name, format_double(x), format_double(y), format_double(z)],
        )
    } else {
        Text::translatable(
            "commands.teleport.success.location.multiple",
            vec![
                Text::literal(targets.len().to_string()),
                format_double(x),
                format_double(y),
                format_double(z),
            ],
        )
    };
    success(host, message, true);
    ok(targets.len())
}

fn teleport_self_to_location(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let me = source_player(host)?;
    let position = context
        .coordinates("location")?
        .position(&host.source().pose);
    teleport_many(host, &[me], position, |target| (target.yaw, target.pitch))
}

fn teleport_self_to_entity(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let me = source_player(host)?;
    let destination = entity(host, context, "destination")?;
    teleport_entities(host, vec![me], destination)
}

fn teleport_entities(
    host: &mut Host<'_>,
    targets: Vec<Target>,
    destination: Target,
) -> CommandResult {
    for target in &targets {
        move_target(
            host,
            target,
            destination.x,
            destination.y,
            destination.z,
            destination.yaw,
            destination.pitch,
        );
    }
    let destination_name = display_name(host, &destination.name);
    let message = if targets.len() == 1 {
        let name = display_name(host, &targets[0].name);
        Text::translatable(
            "commands.teleport.success.entity.single",
            vec![name, destination_name],
        )
    } else {
        Text::translatable(
            "commands.teleport.success.entity.multiple",
            vec![Text::literal(targets.len().to_string()), destination_name],
        )
    };
    success(host, message, true);
    ok(targets.len())
}

fn teleport_to_entity(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = entities(host, context, "targets")?;
    let destination = entity(host, context, "destination")?;
    teleport_entities(host, targets, destination)
}

fn teleport_to_location(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = entities(host, context, "targets")?;
    let source = host.source().pose;
    let position = context.coordinates("location")?.position(&source);
    if let Ok(rotation) = context.rotation("rotation") {
        return teleport_many(host, &targets, position, |target| {
            rotation.resolve(&SourcePose {
                yaw: target.yaw,
                pitch: target.pitch,
                ..source
            })
        });
    }
    if let Ok(facing) = context.coordinates("facingLocation") {
        let look = facing.position(&source);
        return teleport_many(host, &targets, position, |_| look_at(position, look));
    }
    if context.has("facingEntity") {
        let facing = entity(host, context, "facingEntity")?;
        let eyes = !context.used_literal("feet");
        let look = (facing.x, facing.y + if eyes { 1.62 } else { 0.0 }, facing.z);
        let eye_height = 1.62;
        return teleport_many(host, &targets, position, |_| {
            look_at((position.0, position.1 + eye_height, position.2), look)
        });
    }
    teleport_many(host, &targets, position, |target| {
        (target.yaw, target.pitch)
    })
}

/// Nombre que se ve de un objeto: `[Diamante]` con la clave de bloque o de objeto.
pub fn item_display(host: &Host<'_>, id: &str) -> Text {
    let bare = id.strip_prefix("minecraft:").unwrap_or(id);
    let is_block = host
        .hub()
        .blocks()
        .is_some_and(|blocks| blocks.contains(id));
    let key = if is_block {
        format!("block.minecraft.{bare}")
    } else {
        format!("item.minecraft.{bare}")
    };
    Text::literal("[")
        .append(Text::key(key))
        .append(Text::literal("]"))
}

fn item_id(id: &str) -> Result<i32, CommandError> {
    mc_registry::domain::item_registry::item_id(id).ok_or_else(|| {
        CommandError::translated("argument.item.id.invalid", vec![Text::literal(id)])
    })
}

fn give(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = players(host, context, "targets")?;
    let item = context.item("item")?.clone();
    let item_id = item_id(&item.id)?;
    let count = context.int_or("count", 1);
    let max = MAX_STACK * MAX_ALLOWED_ITEMSTACKS;
    if count > max {
        return Err(CommandError::translated(
            "commands.give.failed.toomanyitems",
            vec![Text::literal(max.to_string()), item_display(host, &item.id)],
        ));
    }
    for target in &targets {
        order(host, target.entity_id, PlayerOrder::Give { item_id, count });
    }
    let shown = item_display(host, &item.id);
    let message = if targets.len() == 1 {
        let name = display_name(host, &targets[0].name);
        Text::translatable(
            "commands.give.success.single",
            vec![Text::literal(count.to_string()), shown, name],
        )
    } else {
        Text::translatable(
            "commands.give.success.multiple",
            vec![
                Text::literal(count.to_string()),
                shown,
                Text::literal(targets.len().to_string()),
            ],
        )
    };
    success(host, message, true);
    ok(targets.len())
}

fn clear(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = if context.has("targets") {
        players(host, context, "targets")?
    } else {
        vec![source_player(host)?]
    };
    let item = match context.get("item") {
        Some(ArgValue::Item(item)) => {
            if item.id.starts_with('#') {
                return Err(CommandError::translated(
                    "argument.item.id.invalid",
                    vec![Text::literal(item.id.clone())],
                ));
            }
            Some(item_id(&item.id)?)
        }
        _ => None,
    };
    let max = context.int("maxCount").ok();
    let mut total = 0;
    for target in &targets {
        let (reply, answer) = sync_channel(1);
        order(
            host,
            target.entity_id,
            PlayerOrder::Clear { item, max, reply },
        );
        total += answer.recv_timeout(CLEAR_REPLY_TIMEOUT).unwrap_or(0);
    }
    if total == 0 {
        return Err(if targets.len() == 1 {
            let name = display_name(host, &targets[0].name);
            CommandError::translated("clear.failed.single", vec![name])
        } else {
            CommandError::translated(
                "clear.failed.multiple",
                vec![Text::literal(targets.len().to_string())],
            )
        });
    }
    let base = if max == Some(0) {
        "commands.clear.test"
    } else {
        "commands.clear.success"
    };
    let message = if targets.len() == 1 {
        let name = display_name(host, &targets[0].name);
        Text::translatable(
            format!("{base}.single"),
            vec![Text::literal(total.to_string()), name],
        )
    } else {
        Text::translatable(
            format!("{base}.multiple"),
            vec![
                Text::literal(total.to_string()),
                Text::literal(targets.len().to_string()),
            ],
        )
    };
    success(host, message, true);
    Ok(total)
}

fn kill_targets(host: &mut Host<'_>, targets: Vec<Target>) -> CommandResult {
    let mut removed = Vec::new();
    for target in &targets {
        if target.is_player {
            order(host, target.entity_id, PlayerOrder::Kill);
        } else if host
            .world()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove_mob(target.entity_id)
        {
            removed.push(target.entity_id);
        }
    }
    if !removed.is_empty() {
        host.broadcast(&ClientboundPacket::RemoveEntities { ids: removed });
    }
    let message = single_or_multiple("commands.kill.success", &targets, Vec::new());
    success(host, message, true);
    ok(targets.len())
}

fn kill_self(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    let me = source_player(host)?;
    kill_targets(host, vec![me])
}

fn kill(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = entities(host, context, "targets")?;
    kill_targets(host, targets)
}

fn spawn(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    source_player(host)?;
    host.legacy(LegacyCommand::Spawn)
}

fn block(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    source_player(host)?;
    let name = context.string("name")?;
    host.legacy(LegacyCommand::Block(name))
}

fn egg(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    source_player(host)?;
    let kind = context.string("kind")?;
    host.legacy(LegacyCommand::Egg(kind))
}

fn mobs(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    host.legacy(LegacyCommand::Mobs { clear: false })
}

fn mobs_clear(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    host.legacy(LegacyCommand::Mobs { clear: true })
}

/// Reparte `count` objetos en pilas de `MAX_STACK` (lo que hace `GiveCommand`).
pub fn stacks_for(item_id: i32, count: i32) -> Vec<ItemStack> {
    let mut left = count.max(0);
    let mut stacks = Vec::new();
    while left > 0 {
        let take = left.min(MAX_STACK);
        stacks.push(ItemStack::new(item_id, take));
        left -= take;
    }
    stacks
}
