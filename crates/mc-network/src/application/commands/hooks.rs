//! Comandos cuya sintaxis ya está pero cuyo efecto depende de sistemas de otras fases:
//! `/effect`, `/xp` (`/experience`), `/enchant` y `/summon`. Leen sus argumentos como
//! vanilla y llaman a los `CommandHooks` del `ServerHub`; quien implemente efectos,
//! experiencia o encantamientos solo tiene que registrar sus ganchos.
//! `/summon` ya invoca las criaturas que existen: las pasivas (vaca, cerdo, oveja,
//! gallina) y las hostiles de la fase 3 (zombi, esqueleto, araña, creeper, enderman).
//! Los ganchos del servidor están en `application/game_hooks.rs`.

use std::sync::PoisonError;

use mc_commands::application::{argument, literal, CommandContext, CommandDispatcher};
use mc_commands::domain::arguments::ArgumentType;
use mc_commands::domain::error::CommandResult;
use mc_commands::domain::text::Text;

use super::{entities, ok, player, players, success, Host, Target, LEVEL_GAMEMASTERS};
use crate::domain::mobs::{self, MobKind};
use crate::domain::BlockCoord;
use crate::ports::server_admin::HookTarget;

pub(super) fn register<'h>(dispatcher: &mut CommandDispatcher<Host<'h>>) {
    let effect = || {
        argument(
            "effect",
            ArgumentType::Resource {
                registry: "minecraft:mob_effect",
            },
        )
    };
    dispatcher.register(
        literal("effect")
            .requires(LEVEL_GAMEMASTERS)
            .then(
                literal("clear").executes(effect_clear).then(
                    argument("targets", ArgumentType::entities())
                        .executes(effect_clear)
                        .then(effect().executes(effect_clear)),
                ),
            )
            .then(
                literal("give").then(
                    argument("targets", ArgumentType::entities()).then(
                        effect()
                            .executes(effect_give)
                            .then(
                                argument("seconds", ArgumentType::integer_range(1, 1_000_000))
                                    .executes(effect_give)
                                    .then(
                                        argument("amplifier", ArgumentType::integer_range(0, 255))
                                            .executes(effect_give)
                                            .then(
                                                argument("hideParticles", ArgumentType::Bool)
                                                    .executes(effect_give),
                                            ),
                                    ),
                            )
                            .then(
                                literal("infinite").executes(effect_give).then(
                                    argument("amplifier", ArgumentType::integer_range(0, 255))
                                        .executes(effect_give)
                                        .then(
                                            argument("hideParticles", ArgumentType::Bool)
                                                .executes(effect_give),
                                        ),
                                ),
                            ),
                    ),
                ),
            ),
    );
    let amount = |name: &str, kind: ArgumentType| {
        argument(name, kind)
            .executes(xp_change)
            .then(literal("points").executes(xp_change))
            .then(literal("levels").executes(xp_change))
    };
    dispatcher.register(
        literal("experience")
            .requires(LEVEL_GAMEMASTERS)
            .then(
                literal("add").then(
                    argument("targets", ArgumentType::players())
                        .then(amount("amount", ArgumentType::integer())),
                ),
            )
            .then(
                literal("set").then(
                    argument("targets", ArgumentType::players())
                        .then(amount("amount", ArgumentType::integer_min(0))),
                ),
            )
            .then(
                literal("query").then(
                    argument("target", ArgumentType::player())
                        .then(literal("points").executes(xp_query))
                        .then(literal("levels").executes(xp_query)),
                ),
            ),
    );
    dispatcher.register(
        literal("xp")
            .requires(LEVEL_GAMEMASTERS)
            .redirect(&["experience"]),
    );
    dispatcher.register(
        literal("enchant").requires(LEVEL_GAMEMASTERS).then(
            argument("targets", ArgumentType::entities()).then(
                argument(
                    "enchantment",
                    ArgumentType::Resource {
                        registry: "minecraft:enchantment",
                    },
                )
                .executes(enchant)
                .then(argument("level", ArgumentType::integer_min(0)).executes(enchant)),
            ),
        ),
    );
    dispatcher.register(
        literal("summon").requires(LEVEL_GAMEMASTERS).then(
            argument(
                "entity",
                ArgumentType::Resource {
                    registry: "minecraft:entity_type",
                },
            )
            .executes(summon)
            .then(argument("pos", ArgumentType::Vec3).executes(summon)),
        ),
    );
}

fn hook_targets(targets: &[Target]) -> Vec<HookTarget> {
    targets
        .iter()
        .map(|target| HookTarget {
            entity_id: target.entity_id,
            name: target.name.clone(),
        })
        .collect()
}

fn effect_give(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = entities(host, context, "targets")?;
    let effect = context.string("effect")?;
    let seconds = if context.used_literal("infinite") {
        Some(-1)
    } else {
        context.int("seconds").ok()
    };
    let amplifier = context.int_or("amplifier", 0);
    let hide = context.bool("hideParticles").unwrap_or(false);
    let message = host.hub().hooks().effect_give(
        &hook_targets(&targets),
        &effect,
        seconds,
        amplifier,
        hide,
    )?;
    success(host, message, true);
    ok(targets.len())
}

fn effect_clear(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = if context.has("targets") {
        entities(host, context, "targets")?
    } else {
        vec![super::source_player(host)?]
    };
    let effect = context.string("effect").ok();
    let message = host
        .hub()
        .hooks()
        .effect_clear(&hook_targets(&targets), effect.as_deref())?;
    success(host, message, true);
    ok(targets.len())
}

fn xp_change(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = players(host, context, "targets")?;
    let amount = context.int("amount")?;
    let levels = context.used_literal("levels");
    let set = context.used_literal("set");
    let message = host
        .hub()
        .hooks()
        .experience(&hook_targets(&targets), amount, levels, set)?;
    success(host, message, true);
    ok(targets.len())
}

fn xp_query(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let target = player(host, context, "target")?;
    let levels = context.used_literal("levels");
    let (message, value) = host
        .hub()
        .hooks()
        .experience_query(&hook_targets(&[target])[0], levels)?;
    success(host, message, false);
    Ok(value)
}

fn enchant(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = entities(host, context, "targets")?;
    let enchantment = context.string("enchantment")?;
    let level = context.int_or("level", 1);
    let message = host
        .hub()
        .hooks()
        .enchant(&hook_targets(&targets), &enchantment, level)?;
    success(host, message, true);
    ok(targets.len())
}

fn summon(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let entity = context.string("entity")?;
    let pose = host.source().pose;
    let (x, y, z) = match context.coordinates("pos") {
        Ok(coordinates) => coordinates.position(&pose),
        Err(_) => (pose.x, pose.y, pose.z),
    };
    let bare = entity.strip_prefix("minecraft:").unwrap_or(&entity);
    if let Some(kind) = MobKind::from_name(bare) {
        let entity_id = host.allocate_entity_id();
        let mob = host
            .world()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .summon_mob(
                kind,
                BlockCoord::new(x.floor() as i32, y.floor() as i32, z.floor() as i32),
                entity_id,
            );
        host.broadcast(&mobs::add_packet(&mob));
        host.broadcast(&mobs::sync_packet(&mob));
        if let Some(data) = mobs::data_packet(&mob) {
            host.broadcast(&data);
        }
        let name = Text::key(format!("entity.minecraft.{bare}"));
        success(
            host,
            Text::translatable("commands.summon.success", vec![name]),
            true,
        );
        return Ok(1);
    }
    let message = host.hub().hooks().summon(&entity, (x, y, z))?;
    success(host, message, true);
    Ok(1)
}
