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
    host.world()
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
        .world()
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
        .world()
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
        let mut world = host.world().lock().unwrap_or_else(PoisonError::into_inner);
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
    host.world()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .set_difficulty(level);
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
    host.world()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .set_game_rule(&id, value);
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

fn seed(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    let seed = host.hub().config.seed.to_string();
    // `ComponentUtils.copyOnClickText` entre corchetes.
    let copy = Text::literal(seed.clone())
        .color("green")
        .on_click(ClickAction::CopyToClipboard(seed.clone()))
        .on_hover(Text::key("chat.copy.click"));
    let mut copy = copy;
    copy.style.insertion = Some(seed.clone());
    let shown = Text::literal("[").append(copy).append(Text::literal("]"));
    success(
        host,
        Text::translatable("commands.seed.success", vec![shown]),
        false,
    );
    Ok(host.hub().config.seed as i32)
}

fn blocks<'h>(host: &'h Host<'_>) -> Result<&'h BlockRegistry, CommandError> {
    host.hub().blocks().ok_or_else(|| {
        CommandError::failure(Text::literal("El registro de bloques no está cargado"))
    })
}

fn resolve_block(registry: &BlockRegistry, input: &BlockInput) -> Result<i32, CommandError> {
    if input.id.starts_with('#') {
        return Err(CommandError::translated(
            "argument.block.tag.disallowed",
            vec![],
        ));
    }
    registry
        .resolve(&input.id, &input.properties)
        .map_err(|error| match error {
            BlockStateError::UnknownBlock(id) => {
                CommandError::translated("argument.block.id.invalid", vec![Text::literal(id)])
            }
            BlockStateError::UnknownProperty { block, property } => CommandError::translated(
                "argument.block.property.unknown",
                vec![Text::literal(block), Text::literal(property)],
            ),
            BlockStateError::InvalidValue {
                block,
                property,
                value,
            } => CommandError::translated(
                "argument.block.property.invalid",
                vec![
                    Text::literal(block),
                    Text::literal(value),
                    Text::literal(property),
                ],
            ),
        })
}

/// ¿El estado cumple el predicado de bloque (`/fill ... replace <filtro>`)?
fn matches_predicate(registry: &BlockRegistry, state: i32, predicate: &BlockInput) -> bool {
    let Some(name) = registry.name_of(state) else {
        return false;
    };
    let id = predicate.id.trim_start_matches('#');
    if name != id {
        return false;
    }
    predicate
        .properties
        .iter()
        .all(|(key, value)| registry.property(state, key) == Some(value.as_str()))
}

/// Comprueba que la caja esté dentro del mundo y cargada (`argument.pos.unloaded`).
fn check_area(
    host: &Host<'_>,
    min: (i32, i32, i32),
    max: (i32, i32, i32),
) -> Result<(), CommandError> {
    if min.1 < MIN_Y || max.1 >= MIN_Y + WORLD_HEIGHT as i32 {
        return Err(CommandError::translated("argument.pos.outofworld", vec![]));
    }
    let world = host.world().lock().unwrap_or_else(PoisonError::into_inner);
    for chunk_x in min.0.div_euclid(16)..=max.0.div_euclid(16) {
        for chunk_z in min.2.div_euclid(16)..=max.2.div_euclid(16) {
            if !world.has_terrain(chunk_x, chunk_z) {
                return Err(CommandError::translated("argument.pos.unloaded", vec![]));
            }
        }
    }
    Ok(())
}

fn setblock(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let pose = host.source().pose;
    let (x, y, z) = context.coordinates("pos")?.block(&pose);
    let state = resolve_block(blocks(host)?, context.block("block")?)?;
    check_area(host, (x, y, z), (x, y, z))?;
    let position = BlockCoord::new(x, y, z);
    if last_literal(context) == "keep" {
        let current = host
            .world()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .block_state(position);
        if current != BLOCK_STATE_AIR {
            return Err(CommandError::translated("commands.setblock.failed", vec![]));
        }
    }
    let summary = apply_block_changes(host, &[(position, state)]);
    if summary.changed == 0 {
        return Err(CommandError::translated("commands.setblock.failed", vec![]));
    }
    success(
        host,
        Text::translatable(
            "commands.setblock.success",
            vec![
                Text::literal(x.to_string()),
                Text::literal(y.to_string()),
                Text::literal(z.to_string()),
            ],
        ),
        true,
    );
    Ok(1)
}

fn ordered(a: (i32, i32, i32), b: (i32, i32, i32)) -> ((i32, i32, i32), (i32, i32, i32)) {
    (
        (a.0.min(b.0), a.1.min(b.1), a.2.min(b.2)),
        (a.0.max(b.0), a.1.max(b.1), a.2.max(b.2)),
    )
}

fn volume(min: (i32, i32, i32), max: (i32, i32, i32)) -> i64 {
    i64::from(max.0 - min.0 + 1) * i64::from(max.1 - min.1 + 1) * i64::from(max.2 - min.2 + 1)
}

fn max_modifications(host: &Host<'_>) -> i64 {
    i64::from(
        host.world()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .game_rules()
            .int("max_block_modifications"),
    )
}

fn fill(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let pose = host.source().pose;
    let (min, max) = ordered(
        context.coordinates("from")?.block(&pose),
        context.coordinates("to")?.block(&pose),
    );
    let limit = max_modifications(host);
    let size = volume(min, max);
    if size > limit {
        return Err(CommandError::translated(
            "commands.fill.toobig",
            vec![
                Text::literal(limit.to_string()),
                Text::literal(size.to_string()),
            ],
        ));
    }
    let registry = blocks(host)?;
    let state = resolve_block(registry, context.block("block")?)?;
    check_area(host, min, max)?;
    let mode = if context.has("filter") {
        "replace"
    } else {
        last_literal(context)
    };
    let filter = match context.get("filter") {
        Some(ArgValue::Block(filter)) => Some(filter.clone()),
        _ => None,
    };
    let mut changes = Vec::new();
    {
        let world = host.world().lock().unwrap_or_else(PoisonError::into_inner);
        for x in min.0..=max.0 {
            for y in min.1..=max.1 {
                for z in min.2..=max.2 {
                    let position = BlockCoord::new(x, y, z);
                    let edge = x == min.0
                        || x == max.0
                        || y == min.1
                        || y == max.1
                        || z == min.2
                        || z == max.2;
                    let current = world.block_state(position);
                    let target = match mode {
                        "keep" if current != BLOCK_STATE_AIR => continue,
                        "outline" if !edge => continue,
                        "hollow" if !edge => BLOCK_STATE_AIR,
                        _ => state,
                    };
                    if let Some(filter) = &filter {
                        if !matches_predicate(registry, current, filter) {
                            continue;
                        }
                    }
                    if current != target {
                        changes.push((position, target));
                    }
                }
            }
        }
    }
    let summary = apply_block_changes(host, &changes);
    if summary.changed == 0 {
        return Err(CommandError::translated("commands.fill.failed", vec![]));
    }
    success(
        host,
        Text::translatable(
            "commands.fill.success",
            vec![Text::literal(summary.changed.to_string())],
        ),
        true,
    );
    ok(summary.changed)
}

fn clone(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let pose = host.source().pose;
    let (min, max) = ordered(
        context.coordinates("begin")?.block(&pose),
        context.coordinates("end")?.block(&pose),
    );
    let destination = context.coordinates("destination")?.block(&pose);
    let size = (max.0 - min.0, max.1 - min.1, max.2 - min.2);
    let dest_max = (
        destination.0 + size.0,
        destination.1 + size.1,
        destination.2 + size.2,
    );
    let words: Vec<&str> = context
        .path
        .iter()
        .map(|(_, start, end)| &context.input[*start..*end])
        .collect();
    let masked = words.contains(&"masked");
    let force = words.contains(&"force");
    let moving = words.contains(&"move");
    let overlaps = !(dest_max.0 < min.0
        || destination.0 > max.0
        || dest_max.1 < min.1
        || destination.1 > max.1
        || dest_max.2 < min.2
        || destination.2 > max.2);
    if overlaps && !force {
        return Err(CommandError::translated("commands.clone.overlap", vec![]));
    }
    let limit = max_modifications(host);
    let count = volume(min, max);
    if count > limit {
        return Err(CommandError::translated(
            "commands.clone.toobig",
            vec![
                Text::literal(limit.to_string()),
                Text::literal(count.to_string()),
            ],
        ));
    }
    check_area(host, min, max)?;
    check_area(host, destination, dest_max)?;
    let mut copies = Vec::new();
    {
        let world = host.world().lock().unwrap_or_else(PoisonError::into_inner);
        for x in min.0..=max.0 {
            for y in min.1..=max.1 {
                for z in min.2..=max.2 {
                    let state = world.block_state(BlockCoord::new(x, y, z));
                    if masked && state == BLOCK_STATE_AIR {
                        continue;
                    }
                    let to = BlockCoord::new(
                        destination.0 + x - min.0,
                        destination.1 + y - min.1,
                        destination.2 + z - min.2,
                    );
                    copies.push((BlockCoord::new(x, y, z), to, state));
                }
            }
        }
    }
    let mut changes: Vec<(BlockCoord, i32)> = Vec::new();
    if moving {
        // El origen queda vacío salvo lo que pisa el destino.
        for (from, _, _) in &copies {
            changes.push((*from, BLOCK_STATE_AIR));
        }
    }
    changes.extend(copies.iter().map(|(_, to, state)| (*to, *state)));
    let summary = apply_block_changes(host, &changes);
    let cloned = copies.len();
    if summary.changed == 0 && cloned == 0 {
        return Err(CommandError::translated("commands.clone.failed", vec![]));
    }
    success(
        host,
        Text::translatable(
            "commands.clone.success",
            vec![Text::literal(cloned.to_string())],
        ),
        true,
    );
    ok(cloned)
}
