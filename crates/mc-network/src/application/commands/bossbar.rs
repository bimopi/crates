//! `/bossbar`: barras de jefe personalizadas (`BossBarCommands`).

use mc_commands::application::{argument, literal, CommandContext, CommandDispatcher};
use mc_commands::domain::arguments::{ArgValue, ArgumentType};
use mc_commands::domain::bossbar::{BossBar, BOSSBAR_COLORS, BOSSBAR_STYLES};
use mc_commands::domain::error::{CommandError, CommandResult};
use mc_commands::domain::text::Text;

use super::{name_list, ok, select, success, Host, LEVEL_GAMEMASTERS};
use crate::application::hub::uuid_value;
use crate::domain::server_packets::{BossEventOperation, ServerPacket};
use crate::domain::{ClientboundPacket, Uuid};

pub(super) fn register<'h>(dispatcher: &mut CommandDispatcher<Host<'h>>) {
    let id = || argument("id", ArgumentType::ResourceLocation).suggests(suggest_bars);
    let mut colors = literal("color");
    for color in BOSSBAR_COLORS {
        colors = colors.then(literal(color).executes(set_color));
    }
    let mut styles = literal("style");
    for style in BOSSBAR_STYLES {
        styles = styles.then(literal(style).executes(set_style));
    }
    dispatcher.register(
        literal("bossbar")
            .requires(LEVEL_GAMEMASTERS)
            .then(
                literal("add").then(
                    argument("id", ArgumentType::ResourceLocation)
                        .then(argument("name", ArgumentType::Component).executes(add)),
                ),
            )
            .then(literal("remove").then(id().executes(remove)))
            .then(literal("list").executes(list))
            .then(
                literal("set").then(
                    id().then(
                        literal("name")
                            .then(argument("name", ArgumentType::Component).executes(set_name)),
                    )
                    .then(colors)
                    .then(styles)
                    .then(
                        literal("value").then(
                            argument("value", ArgumentType::integer_min(0)).executes(set_value),
                        ),
                    )
                    .then(
                        literal("max")
                            .then(argument("max", ArgumentType::integer_min(1)).executes(set_max)),
                    )
                    .then(
                        literal("visible")
                            .then(argument("visible", ArgumentType::Bool).executes(set_visible)),
                    )
                    .then(
                        literal("players").executes(set_players).then(
                            argument("targets", ArgumentType::players()).executes(set_players),
                        ),
                    ),
                ),
            )
            .then(
                literal("get").then(
                    id().then(literal("value").executes(get))
                        .then(literal("max").executes(get))
                        .then(literal("visible").executes(get))
                        .then(literal("players").executes(get)),
                ),
            ),
    );
}

fn suggest_bars(host: &Host<'_>, _: &CommandContext) -> Vec<String> {
    host.hub().bossbars().ids()
}

fn bar(host: &Host<'_>, context: &CommandContext) -> Result<BossBar, CommandError> {
    let id = context.string("id")?;
    host.hub().bossbars().get(&id).cloned().ok_or_else(|| {
        CommandError::translated("commands.bossbar.unknown", vec![Text::literal(id)])
    })
}

fn flags(_: &BossBar) -> u8 {
    0
}

pub fn add_operation(bar: &BossBar) -> BossEventOperation {
    BossEventOperation::Add {
        name: bar.name.clone(),
        progress: bar.progress(),
        color: i32::from(bar.color),
        overlay: i32::from(bar.style),
        flags: flags(bar),
    }
}

/// Manda una operación de la barra a sus jugadores conectados.
fn to_viewers(host: &mut Host<'_>, bar: &BossBar, operation: BossEventOperation) {
    if !bar.visible {
        return;
    }
    let packet = ClientboundPacket::Server(ServerPacket::BossEvent {
        uuid: Uuid::from_u128(bar.uuid),
        operation,
    });
    for player in host.hub().players() {
        if bar.players.contains(&uuid_value(player.uuid)) {
            host.send_to(player.entity_id, &packet);
        }
    }
}

fn edit(host: &mut Host<'_>, id: &str, change: impl FnOnce(&mut BossBar)) -> Option<BossBar> {
    let mut bars = host.hub().bossbars();
    let bar = bars.get_mut(id)?;
    change(bar);
    Some(bar.clone())
}

fn add(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let id = context.string("id")?;
    let name = context.text("name")?;
    let added = host.hub().bossbars().add(&id, name).cloned();
    let Some(bar) = added else {
        return Err(CommandError::translated(
            "commands.bossbar.create.failed",
            vec![Text::literal(id)],
        ));
    };
    success(
        host,
        Text::translatable("commands.bossbar.create.success", vec![bar.display_name()]),
        true,
    );
    Ok(host.hub().bossbars().all().count() as i32)
}

fn remove(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let bar = bar(host, context)?;
    to_viewers(host, &bar, BossEventOperation::Remove);
    host.hub().bossbars().remove(&bar.id);
    success(
        host,
        Text::translatable("commands.bossbar.remove.success", vec![bar.display_name()]),
        true,
    );
    Ok(host.hub().bossbars().all().count() as i32)
}

fn list(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    let bars: Vec<BossBar> = host.hub().bossbars().all().cloned().collect();
    if bars.is_empty() {
        success(host, Text::key("commands.bossbar.list.bars.none"), false);
        return Ok(0);
    }
    let mut shown = Text::empty();
    for (index, bar) in bars.iter().enumerate() {
        if index > 0 {
            shown = shown.append(Text::literal(", "));
        }
        shown = shown.append(bar.display_name());
    }
    success(
        host,
        Text::translatable(
            "commands.bossbar.list.bars.some",
            vec![Text::literal(bars.len().to_string()), shown],
        ),
        false,
    );
    ok(bars.len())
}

fn set_name(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let current = bar(host, context)?;
    let name = context.text("name")?;
    if current.name == name {
        return Err(CommandError::translated(
            "commands.bossbar.set.name.unchanged",
            vec![],
        ));
    }
    let updated = edit(host, &current.id, |bar| bar.name = name.clone()).unwrap_or(current);
    to_viewers(host, &updated, BossEventOperation::UpdateName(name));
    success(
        host,
        Text::translatable(
            "commands.bossbar.set.name.success",
            vec![updated.display_name()],
        ),
        true,
    );
    Ok(0)
}

fn last_word(context: &CommandContext) -> &str {
    context
        .path
        .last()
        .map_or("", |(_, start, end)| &context.input[*start..*end])
}

fn set_color(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let current = bar(host, context)?;
    let color = BOSSBAR_COLORS
        .iter()
        .position(|name| *name == last_word(context))
        .unwrap_or(0) as u8;
    if current.color == color {
        return Err(CommandError::translated(
            "commands.bossbar.set.color.unchanged",
            vec![],
        ));
    }
    let updated = edit(host, &current.id, |bar| bar.color = color).unwrap_or(current);
    to_viewers(
        host,
        &updated,
        BossEventOperation::UpdateStyle {
            color: i32::from(updated.color),
            overlay: i32::from(updated.style),
        },
    );
    success(
        host,
        Text::translatable(
            "commands.bossbar.set.color.success",
            vec![updated.display_name()],
        ),
        true,
    );
    Ok(0)
}

fn set_style(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let current = bar(host, context)?;
    let style = BOSSBAR_STYLES
        .iter()
        .position(|name| *name == last_word(context))
        .unwrap_or(0) as u8;
    if current.style == style {
        return Err(CommandError::translated(
            "commands.bossbar.set.style.unchanged",
            vec![],
        ));
    }
    let updated = edit(host, &current.id, |bar| bar.style = style).unwrap_or(current);
    to_viewers(
        host,
        &updated,
        BossEventOperation::UpdateStyle {
            color: i32::from(updated.color),
            overlay: i32::from(updated.style),
        },
    );
    success(
        host,
        Text::translatable(
            "commands.bossbar.set.style.success",
            vec![updated.display_name()],
        ),
        true,
    );
    Ok(0)
}

fn set_value(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let current = bar(host, context)?;
    let value = context.int("value")?;
    if current.value == value {
        return Err(CommandError::translated(
            "commands.bossbar.set.value.unchanged",
            vec![],
        ));
    }
    let updated = edit(host, &current.id, |bar| bar.value = value).unwrap_or(current);
    to_viewers(
        host,
        &updated,
        BossEventOperation::UpdateProgress(updated.progress()),
    );
    success(
        host,
        Text::translatable(
            "commands.bossbar.set.value.success",
            vec![updated.display_name(), Text::literal(value.to_string())],
        ),
        true,
    );
    Ok(value)
}

fn set_max(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let current = bar(host, context)?;
    let max = context.int("max")?;
    if current.max == max {
        return Err(CommandError::translated(
            "commands.bossbar.set.max.unchanged",
            vec![],
        ));
    }
    let updated = edit(host, &current.id, |bar| bar.max = max).unwrap_or(current);
    to_viewers(
        host,
        &updated,
        BossEventOperation::UpdateProgress(updated.progress()),
    );
    success(
        host,
        Text::translatable(
            "commands.bossbar.set.max.success",
            vec![updated.display_name(), Text::literal(max.to_string())],
        ),
        true,
    );
    Ok(max)
}

fn set_visible(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let current = bar(host, context)?;
    let visible = context.bool("visible")?;
    if current.visible == visible {
        let key = if visible {
            "commands.bossbar.set.visibility.unchanged.visible"
        } else {
            "commands.bossbar.set.visibility.unchanged.hidden"
        };
        return Err(CommandError::translated(key, vec![]));
    }
    if !visible {
        to_viewers(host, &current, BossEventOperation::Remove);
    }
    let updated = edit(host, &current.id, |bar| bar.visible = visible).unwrap_or(current);
    if visible {
        let operation = add_operation(&updated);
        to_viewers(host, &updated, operation);
    }
    let key = if visible {
        "commands.bossbar.set.visible.success.visible"
    } else {
        "commands.bossbar.set.visible.success.hidden"
    };
    success(
        host,
        Text::translatable(key, vec![updated.display_name()]),
        true,
    );
    Ok(0)
}

fn set_players(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let current = bar(host, context)?;
    let targets = match context.get("targets") {
        Some(ArgValue::Selector(selector)) => select(host, selector)
            .into_iter()
            .filter(|target| target.is_player)
            .collect(),
        _ => Vec::new(),
    };
    let wanted: Vec<u128> = targets
        .iter()
        .map(|target| uuid_value(target.uuid))
        .collect();
    let mut sorted_wanted = wanted.clone();
    sorted_wanted.sort_unstable();
    let mut sorted_current = current.players.clone();
    sorted_current.sort_unstable();
    if sorted_wanted == sorted_current {
        return Err(CommandError::translated(
            "commands.bossbar.set.players.unchanged",
            vec![],
        ));
    }
    // Se quita a quien ya no está y se añade a los nuevos.
    let leaving = BossBar {
        players: current
            .players
            .iter()
            .copied()
            .filter(|uuid| !wanted.contains(uuid))
            .collect(),
        ..current.clone()
    };
    to_viewers(host, &leaving, BossEventOperation::Remove);
    let updated =
        edit(host, &current.id, |bar| bar.players = wanted.clone()).unwrap_or(current.clone());
    let joining = BossBar {
        players: wanted
            .iter()
            .copied()
            .filter(|uuid| !current.players.contains(uuid))
            .collect(),
        ..updated.clone()
    };
    let operation = add_operation(&joining);
    to_viewers(host, &joining, operation);
    let names: Vec<String> = targets.iter().map(|target| target.name.clone()).collect();
    let message = if names.is_empty() {
        Text::translatable(
            "commands.bossbar.set.players.success.none",
            vec![updated.display_name()],
        )
    } else {
        Text::translatable(
            "commands.bossbar.set.players.success.some",
            vec![
                updated.display_name(),
                Text::literal(names.len().to_string()),
                name_list(&names),
            ],
        )
    };
    success(host, message, true);
    ok(names.len())
}

fn get(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let bar = bar(host, context)?;
    let display = bar.display_name();
    match last_word(context) {
        "value" => {
            success(
                host,
                Text::translatable(
                    "commands.bossbar.get.value",
                    vec![display, Text::literal(bar.value.to_string())],
                ),
                false,
            );
            Ok(bar.value)
        }
        "max" => {
            success(
                host,
                Text::translatable(
                    "commands.bossbar.get.max",
                    vec![display, Text::literal(bar.max.to_string())],
                ),
                false,
            );
            Ok(bar.max)
        }
        "visible" => {
            let key = if bar.visible {
                "commands.bossbar.get.visible.visible"
            } else {
                "commands.bossbar.get.visible.hidden"
            };
            success(host, Text::translatable(key, vec![display]), false);
            Ok(i32::from(bar.visible))
        }
        _ => {
            let names: Vec<String> = host
                .hub()
                .players()
                .into_iter()
                .filter(|player| bar.players.contains(&uuid_value(player.uuid)))
                .map(|player| player.name)
                .collect();
            if names.is_empty() {
                success(
                    host,
                    Text::translatable("commands.bossbar.get.players.none", vec![display]),
                    false,
                );
            } else {
                success(
                    host,
                    Text::translatable(
                        "commands.bossbar.get.players.some",
                        vec![
                            display,
                            Text::literal(names.len().to_string()),
                            name_list(&names),
                        ],
                    ),
                    false,
                );
            }
            ok(names.len())
        }
    }
}
