//! Comandos del mundo: `/time`, `/weather`, `/difficulty`, `/gamerule`, `/seed`,
//! `/setblock`, `/fill` y `/clone`.

use std::sync::PoisonError;

use mc_commands::application::{argument, literal, CommandContext, CommandDispatcher, NodeBuilder};
use mc_commands::domain::arguments::{ArgValue, ArgumentType, BlockInput};
use mc_commands::domain::error::{CommandError, CommandResult};
use mc_commands::domain::gamerules::{RuleValue, GAME_RULES};
use mc_commands::domain::text::{ClickAction, Text};

use super::{apply_block_changes, ok, success, Host, LEVEL_GAMEMASTERS};
use crate::application::world_tick;
use crate::domain::block_registry::{BlockRegistry, BlockStateError};
use crate::domain::flat_world::{BLOCK_STATE_AIR, MIN_Y, WORLD_HEIGHT};
use crate::domain::{BlockCoord, ClientboundPacket};

const DAY_LENGTH: i64 = 24_000;

pub(super) fn register<'h>(dispatcher: &mut CommandDispatcher<Host<'h>>) {
    let set_time = |name: &str, executor| literal(name).executes(executor);
    dispatcher.register(
        literal("time")
            .requires(LEVEL_GAMEMASTERS)
            .then(
                literal("set")
                    .then(set_time("day", time_set_named))
                    .then(set_time("noon", time_set_named))
                    .then(set_time("night", time_set_named))
                    .then(set_time("midnight", time_set_named))
                    .then(argument("time", ArgumentType::Time { min: 0 }).executes(time_set)),
            )
            .then(
                literal("add")
                    .then(argument("time", ArgumentType::Time { min: 0 }).executes(time_add)),
            )
            .then(
                literal("query")
                    .then(literal("daytime").executes(time_query))
                    .then(literal("gametime").executes(time_query))
                    .then(literal("day").executes(time_query)),
            ),
    );
    let weather = |name: &str| {
        literal(name)
            .executes(weather)
            .then(argument("duration", ArgumentType::Time { min: 1 }).executes(weather))
    };
    dispatcher.register(
        literal("weather")
            .requires(LEVEL_GAMEMASTERS)
            .then(weather("clear"))
            .then(weather("rain"))
            .then(weather("thunder")),
    );
    let mut difficulty = literal("difficulty")
        .requires(LEVEL_GAMEMASTERS)
        .executes(difficulty_query);
    for name in DIFFICULTIES {
        difficulty = difficulty.then(literal(name).executes(difficulty_set));
    }
    dispatcher.register(difficulty);
    let mut gamerule: NodeBuilder<Host<'h>> = literal("gamerule").requires(LEVEL_GAMEMASTERS);
    for rule in GAME_RULES.iter() {
        let value = match rule.default {
            RuleValue::Bool(_) => ArgumentType::Bool,
            RuleValue::Int(_) => ArgumentType::Integer {
                min: rule.min,
                max: rule.max,
            },
        };
        for name in [rule.id.to_owned(), format!("minecraft:{}", rule.id)] {
            gamerule = gamerule.then(
                literal(&name)
                    .executes(gamerule_query)
                    .then(argument("value", value.clone()).executes(gamerule_set)),
            );
        }
    }
    dispatcher.register(gamerule);
    dispatcher.register(literal("seed").requires(LEVEL_GAMEMASTERS).executes(seed));
    dispatcher.register(
        literal("setblock").requires(LEVEL_GAMEMASTERS).then(
            argument("pos", ArgumentType::BlockPos)
                .then(block_modes(argument("block", ArgumentType::BlockState))),
        ),
    );
    let mut fill_block = argument("block", ArgumentType::BlockState).executes(fill);
    for mode in ["destroy", "hollow", "keep", "outline", "strict"] {
        fill_block = fill_block.then(literal(mode).executes(fill));
    }
    fill_block = fill_block.then(
        literal("replace")
            .executes(fill)
            .then(argument("filter", ArgumentType::BlockPredicate).executes(fill)),
    );
    dispatcher.register(
        literal("fill").requires(LEVEL_GAMEMASTERS).then(
            argument("from", ArgumentType::BlockPos)
                .then(argument("to", ArgumentType::BlockPos).then(fill_block)),
        ),
    );
    dispatcher.register(
        literal("clone").requires(LEVEL_GAMEMASTERS).then(
            argument("begin", ArgumentType::BlockPos).then(
                argument("end", ArgumentType::BlockPos).then(
                    argument("destination", ArgumentType::BlockPos)
                        .executes(clone)
                        .then(clone_flags(literal("replace")))
                        .then(clone_flags(literal("masked"))),
                ),
            ),
        ),
    );
}

fn block_modes<'h>(node: NodeBuilder<Host<'h>>) -> NodeBuilder<Host<'h>> {
    let mut node = node.executes(setblock);
    for mode in ["destroy", "keep", "replace", "strict"] {
        node = node.then(literal(mode).executes(setblock));
    }
    node
}

fn clone_flags<'h>(node: NodeBuilder<Host<'h>>) -> NodeBuilder<Host<'h>> {
    node.executes(clone)
        .then(literal("force").executes(clone))
        .then(literal("move").executes(clone))
        .then(literal("normal").executes(clone))
}

const DIFFICULTIES: [&str; 4] = ["peaceful", "easy", "normal", "hard"];

/// El último literal del camino (`/time set noon` → `noon`).
fn last_literal(context: &CommandContext) -> &str {
    context
        .path
        .last()
        .map_or("", |(_, start, end)| &context.input[*start..*end])
}

/// El segundo nodo del camino (`/gamerule keep_inventory` → `keep_inventory`).
fn second_word(context: &CommandContext) -> &str {
    context
        .path
        .get(1)
        .map_or("", |(_, start, end)| &context.input[*start..*end])
}

fn apply_time(host: &mut Host<'_>, ticks: i64) {
    host.overworld()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .set_time(ticks);
    host.broadcast(&ClientboundPacket::SetTime { total_ticks: ticks });
}

fn time_set_to(host: &mut Host<'_>, day_time: i64) -> CommandResult {
    // Como `TimeCommand.setTime`: la hora pasa a ser exactamente esa.
    apply_time(host, day_time);
    success(
        host,
        Text::translatable(
            "commands.time.set",
            vec![Text::literal(day_time.to_string())],
        ),
        true,
    );
    Ok(day_time.rem_euclid(DAY_LENGTH) as i32)
}

fn time_set_named(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let ticks = match last_literal(context) {
        "noon" => 6000,
        "night" => 13000,
        "midnight" => 18000,
        _ => 1000,
    };
    time_set_to(host, ticks)
}

fn time_set(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let ticks = i64::from(context.int("time")?);
    time_set_to(host, ticks)
}

fn time_add(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let add = i64::from(context.int("time")?);
    let current = host
        .overworld()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .time();
    apply_time(host, current + add);
    let day_time = (current + add).rem_euclid(DAY_LENGTH);
    success(
        host,
        Text::translatable(
            "commands.time.set",
            vec![Text::literal(day_time.to_string())],
        ),
        true,
    );
    Ok(day_time as i32)
}

fn time_query(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let time = host
        .overworld()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .time();
    let (key, value) = match last_literal(context) {
        "gametime" => ("commands.time.query.gametime", time),
        "day" => ("commands.time.query", time / DAY_LENGTH),
        _ => ("commands.time.query", time.rem_euclid(DAY_LENGTH)),
    };
    let value = i32::try_from(value).unwrap_or(i32::MAX);
    success(
        host,
        Text::translatable(key, vec![Text::literal(value.to_string())]),
        false,
    );
    Ok(value)
}

fn weather(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let kind = context
        .path
        .iter()
        .map(|(_, start, end)| &context.input[*start..*end])
        .find(|word| ["clear", "rain", "thunder"].contains(word))
        .unwrap_or("clear");
    let weather = match kind {
        "rain" => 1,
        "thunder" => 2,
        _ => 0,
    };
    {
        let mut world = host.overworld().lock().unwrap_or_else(PoisonError::into_inner);
        match context.int("duration") {
            Ok(ticks) => world.set_weather_for(weather, ticks),
            Err(_) => world.set_weather(weather),
        }
    }
    for packet in world_tick::weather_packets(weather) {
        host.broadcast(&packet);
    }
    success(
        host,
        Text::key(format!("commands.weather.set.{kind}")),
        true,
    );
    Ok(context.int("duration").unwrap_or(0))
}

fn difficulty_text(level: i32) -> Text {
    let name = DIFFICULTIES
        .get(level.clamp(0, 3) as usize)
        .copied()
        .unwrap_or("normal");
    Text::key(format!("options.difficulty.{name}"))
}

fn difficulty_query(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    let level = host
        .world()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .difficulty();
    success(
        host,
        Text::translatable("commands.difficulty.query", vec![difficulty_text(level)]),
        false,
    );
    Ok(level)
}

fn difficulty_set(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let name = last_literal(context);
    let level = DIFFICULTIES
        .iter()
        .position(|candidate| *candidate == name)
        .unwrap_or(2) as i32;
    let current = host
        .world()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .difficulty();
    if current == level {
        return Err(CommandError::translated(
            "commands.difficulty.failure",
            vec![Text::key(format!("options.difficulty.{name}"))],
        ));
    }
    for world in host.all_worlds() {
        world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_difficulty(level);
    }
    // Vanilla lo anuncia a todos (antes solo lo veía quien ejecutaba el comando).
    host.broadcast(&ClientboundPacket::ChangeDifficulty {
        level,
        locked: false,
    });
    success(
        host,
        Text::translatable("commands.difficulty.success", vec![difficulty_text(level)]),
        true,
    );
    Ok(0)
}

fn rule_id(context: &CommandContext) -> String {
    let word = second_word(context);
    word.strip_prefix("minecraft:").unwrap_or(word).to_owned()
}

fn gamerule_query(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let id = rule_id(context);
    let value = host
        .world()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .game_rules()
        .get(&id)
        .ok_or_else(|| CommandError::translated("command.unknown.argument", vec![]))?;
    success(
        host,
        Text::translatable(
            "commands.gamerule.query",
            vec![Text::literal(id.clone()), Text::literal(value.serialize())],
        ),
        false,
    );
    Ok(value.command_result())
}

fn gamerule_set(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let id = rule_id(context);
    let value = match context.get("value") {
        Some(ArgValue::Bool(value)) => RuleValue::Bool(*value),
        Some(ArgValue::Int(value)) => RuleValue::Int(*value),
        _ => return Err(CommandError::translated("command.unknown.argument", vec![])),
    };
    let current = host
        .world()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .game_rules()
        .get(&id);
    if current == Some(value) {
        return Err(CommandError::translated(
            "commands.gamerule.not_set",
            vec![Text::literal(id.clone()), Text::literal(value.serialize())],
        ));
    }
    for world in host.all_worlds() {
        world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_game_rule(&id, value);
    }
    if id == "immediate_respawn" {
        if let RuleValue::Bool(enabled) = value {
            host.broadcast(&ClientboundPacket::GameEvent {
                event: 11,
                param: if enabled { 1.0 } else { 0.0 },
            });
        }
    } else if id == "reduced_debug_info" {
        if let RuleValue::Bool(enabled) = value {
            let event = if enabled { 22 } else { 23 };
            for player in host.online() {
                host.send_to(
                    player.entity_id,
                    &ClientboundPacket::Server(
                        crate::domain::server_packets::ServerPacket::EntityEvent {
                            entity_id: player.entity_id,
                            event,
                        },
                    ),
                );
            }
        }
    }
    success(
        host,
        Text::translatable(
            "commands.gamerule.set",
            vec![Text::literal(id.clone()), Text::literal(value.serialize())],
        ),
        true,
    );
    Ok(value.command_result())
}
include!("world/seed_to_clone.rs");
