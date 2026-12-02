//! `/scoreboard` y `/team`: objetivos, puntuaciones, huecos de visualización y
//! equipos. Cada cambio se anuncia a todos con su paquete (`ServerScoreboard`).

use mc_commands::application::{argument, literal, CommandContext, CommandDispatcher, NodeBuilder};
use mc_commands::domain::arguments::{ArgValue, ArgumentType};
use mc_commands::domain::error::{CommandError, CommandResult};
use mc_commands::domain::scoreboard::{
    color_index, display_slot, RenderType, ScoreboardChange, Team, COLLISION_NAMES,
    SIMPLE_CRITERIA, VISIBILITY_NAMES,
};
use mc_commands::domain::text::{Text, NAMED_COLORS};

use super::{ok, select, success, Host, LEVEL_GAMEMASTERS};
use crate::domain::server_packets::{ServerPacket, TeamAction, TeamParameters};
use crate::domain::ClientboundPacket;

pub(super) fn register<'h>(dispatcher: &mut CommandDispatcher<Host<'h>>) {
    let holders =
        |name: &str, multiple: bool| argument(name, ArgumentType::ScoreHolder { multiple });
    let objective = || argument("objective", ArgumentType::Objective).suggests(suggest_objectives);
    dispatcher.register(
        literal("scoreboard")
            .requires(LEVEL_GAMEMASTERS)
            .then(
                literal("objectives")
                    .then(literal("list").executes(objectives_list))
                    .then(
                        literal("add").then(
                            argument("objective", ArgumentType::word()).then(
                                argument("criteria", ArgumentType::ObjectiveCriteria)
                                    .suggests(suggest_criteria)
                                    .executes(objectives_add)
                                    .then(
                                        argument("displayName", ArgumentType::Component)
                                            .executes(objectives_add),
                                    ),
                            ),
                        ),
                    )
                    .then(literal("remove").then(objective().executes(objectives_remove)))
                    .then(
                        literal("setdisplay").then(
                            argument("slot", ArgumentType::ScoreboardSlot)
                                .executes(objectives_setdisplay)
                                .then(objective().executes(objectives_setdisplay)),
                        ),
                    )
                    .then(
                        literal("modify").then(
                            objective()
                                .then(
                                    literal("displayname").then(
                                        argument("displayName", ArgumentType::Component)
                                            .executes(objectives_modify),
                                    ),
                                )
                                .then(
                                    literal("rendertype")
                                        .then(literal("hearts").executes(objectives_modify))
                                        .then(literal("integer").executes(objectives_modify)),
                                ),
                        ),
                    ),
            )
            .then(
                literal("players")
                    .then(
                        literal("list")
                            .executes(players_list)
                            .then(holders("target", false).executes(players_list)),
                    )
                    .then(literal("set").then(
                        holders("targets", true).then(objective().then(
                            argument("score", ArgumentType::integer()).executes(players_set),
                        )),
                    ))
                    .then(
                        literal("add").then(holders("targets", true).then(objective().then(
                            argument("score", ArgumentType::integer_min(0)).executes(players_add),
                        ))),
                    )
                    .then(
                        literal("remove").then(
                            holders("targets", true).then(
                                objective().then(
                                    argument("score", ArgumentType::integer_min(0))
                                        .executes(players_remove),
                                ),
                            ),
                        ),
                    )
                    .then(
                        literal("reset").then(
                            holders("targets", true)
                                .executes(players_reset)
                                .then(objective().executes(players_reset)),
                        ),
                    )
                    .then(
                        literal("get")
                            .then(holders("target", false).then(objective().executes(players_get))),
                    )
                    .then(
                        literal("enable").then(
                            holders("targets", true).then(objective().executes(players_enable)),
                        ),
                    )
                    .then(
                        literal("operation").then(
                            holders("targets", true).then(
                                argument("targetObjective", ArgumentType::Objective)
                                    .suggests(suggest_objectives)
                                    .then(
                                        argument("operation", ArgumentType::Operation).then(
                                            holders("source", true).then(
                                                argument(
                                                    "sourceObjective",
                                                    ArgumentType::Objective,
                                                )
                                                .suggests(suggest_objectives)
                                                .executes(players_operation),
                                            ),
                                        ),
                                    ),
                            ),
                        ),
                    ),
            ),
    );
    let team = || argument("team", ArgumentType::Team).suggests(suggest_teams);
    let options = |name: &str, values: &[&str]| {
        let mut node: NodeBuilder<Host<'h>> = literal(name);
        for value in values {
            node = node.then(literal(value).executes(team_modify));
        }
        node
    };
    dispatcher.register(
        literal("team")
            .requires(LEVEL_GAMEMASTERS)
            .then(
                literal("list")
                    .executes(team_list)
                    .then(team().executes(team_list)),
            )
            .then(
                literal("add").then(
                    argument("team", ArgumentType::word())
                        .executes(team_add)
                        .then(argument("displayName", ArgumentType::Component).executes(team_add)),
                ),
            )
            .then(literal("remove").then(team().executes(team_remove)))
            .then(literal("empty").then(team().executes(team_empty)))
            .then(
                literal("join").then(
                    team().executes(team_join).then(
                        argument("members", ArgumentType::ScoreHolder { multiple: true })
                            .executes(team_join),
                    ),
                ),
            )
            .then(
                literal("leave").then(
                    argument("members", ArgumentType::ScoreHolder { multiple: true })
                        .executes(team_leave),
                ),
            )
            .then(
                literal("modify").then(
                    team()
                        .then(literal("displayName").then(
                            argument("displayName", ArgumentType::Component).executes(team_modify),
                        ))
                        .then(
                            literal("color").then(
                                argument("value", ArgumentType::TeamColor).executes(team_modify),
                            ),
                        )
                        .then(
                            literal("friendlyFire").then(
                                argument("allowed", ArgumentType::Bool).executes(team_modify),
                            ),
                        )
                        .then(
                            literal("seeFriendlyInvisibles").then(
                                argument("allowed", ArgumentType::Bool).executes(team_modify),
                            ),
                        )
                        .then(options("nametagVisibility", &VISIBILITY_NAMES))
                        .then(options("deathMessageVisibility", &VISIBILITY_NAMES))
                        .then(options("collisionRule", &COLLISION_NAMES))
                        .then(literal("prefix").then(
                            argument("prefix", ArgumentType::Component).executes(team_modify),
                        ))
                        .then(literal("suffix").then(
                            argument("suffix", ArgumentType::Component).executes(team_modify),
                        )),
                ),
            ),
    );
}

fn suggest_objectives(host: &Host<'_>, _: &CommandContext) -> Vec<String> {
    host.hub()
        .scoreboard()
        .objectives()
        .map(|objective| objective.name.clone())
        .collect()
}

fn suggest_teams(host: &Host<'_>, _: &CommandContext) -> Vec<String> {
    host.hub()
        .scoreboard()
        .teams()
        .map(|team| team.name.clone())
        .collect()
}

fn suggest_criteria(_: &Host<'_>, _: &CommandContext) -> Vec<String> {
    SIMPLE_CRITERIA
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

pub fn team_parameters(team: &Team) -> TeamParameters {
    TeamParameters {
        display_name: team.display_name.clone(),
        prefix: team.prefix.clone(),
        suffix: team.suffix.clone(),
        name_tag_visibility: i32::from(team.name_tag_visibility),
        collision_rule: i32::from(team.collision_rule),
        color: team.color.map(i32::from),
        options: team.options(),
    }
}

/// El paquete que anuncia un cambio del marcador.
pub fn change_packet(change: ScoreboardChange) -> ServerPacket {
    match change {
        ScoreboardChange::ObjectiveAdded(objective)
        | ScoreboardChange::ObjectiveUpdated(objective) => ServerPacket::SetObjective {
            method: 0,
            name: objective.name,
            display_name: objective.display_name,
            hearts: objective.render_type == RenderType::Hearts,
        },
        ScoreboardChange::ObjectiveRemoved(name) => ServerPacket::SetObjective {
            name,
            method: 1,
            display_name: Text::empty(),
            hearts: false,
        },
        ScoreboardChange::Display { slot, objective } => ServerPacket::SetDisplayObjective {
            slot: i32::from(slot),
            objective,
        },
        ScoreboardChange::Score {
            holder,
            objective,
            value,
        } => ServerPacket::SetScore {
            holder,
            objective,
            value,
        },
        ScoreboardChange::ScoreReset { holder, objective } => {
            ServerPacket::ResetScore { holder, objective }
        }
        ScoreboardChange::TeamAdded(team) => ServerPacket::SetPlayerTeam {
            name: team.name.clone(),
            action: TeamAction::Add {
                parameters: team_parameters(&team),
                players: team.members.clone(),
            },
        },
        ScoreboardChange::TeamUpdated(team) => ServerPacket::SetPlayerTeam {
            name: team.name.clone(),
            action: TeamAction::Change(team_parameters(&team)),
        },
        ScoreboardChange::TeamRemoved(name) => ServerPacket::SetPlayerTeam {
            name,
            action: TeamAction::Remove,
        },
        ScoreboardChange::TeamJoined { team, members } => ServerPacket::SetPlayerTeam {
            name: team,
            action: TeamAction::Join(members),
        },
        ScoreboardChange::TeamLeft { team, members } => ServerPacket::SetPlayerTeam {
            name: team,
            action: TeamAction::Leave(members),
        },
    }
}

/// El método de un objetivo cambiado es 2 (`METHOD_CHANGE`), no 0.
fn announce(host: &mut Host<'_>, changes: Vec<ScoreboardChange>) {
    for change in changes {
        let updated = matches!(change, ScoreboardChange::ObjectiveUpdated(_));
        let mut packet = change_packet(change);
        if let (true, ServerPacket::SetObjective { method, .. }) = (updated, &mut packet) {
            *method = 2;
        }
        host.broadcast(&ClientboundPacket::Server(packet));
    }
}

fn objective_name(
    context: &CommandContext,
    name: &str,
    host: &Host<'_>,
) -> Result<String, CommandError> {
    let objective = context.string(name)?;
    if host.hub().scoreboard().objective(&objective).is_none() {
        return Err(CommandError::translated(
            "arguments.objective.notFound",
            vec![Text::literal(objective)],
        ));
    }
    Ok(objective)
}

fn objective_display(host: &Host<'_>, name: &str) -> Text {
    host.hub()
        .scoreboard()
        .objective(name)
        .map(|objective| {
            Text::literal("[")
                .append(objective.display_name.clone())
                .append(Text::literal("]"))
                .on_hover(Text::literal(objective.name.clone()))
        })
        .unwrap_or_else(|| Text::literal(name))
}

fn objectives_list(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    let names: Vec<String> = host
        .hub()
        .scoreboard()
        .objectives()
        .map(|objective| objective.name.clone())
        .collect();
    if names.is_empty() {
        success(
            host,
            Text::key("commands.scoreboard.objectives.list.empty"),
            false,
        );
        return Ok(0);
    }
    let mut list = Text::empty();
    for (index, name) in names.iter().enumerate() {
        if index > 0 {
            list = list.append(Text::literal(", "));
        }
        list = list.append(objective_display(host, name));
    }
    success(
        host,
        Text::translatable(
            "commands.scoreboard.objectives.list.success",
            vec![Text::literal(names.len().to_string()), list],
        ),
        false,
    );
    ok(names.len())
}

fn objectives_add(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let name = context.string("objective")?;
    let criteria = context.string("criteria")?;
    if !SIMPLE_CRITERIA.contains(&criteria.as_str()) && !criteria.contains(':') {
        return Err(CommandError::translated(
            "argument.criteria.invalid",
            vec![Text::literal(criteria)],
        ));
    }
    let display = context.text("displayName").ok();
    let change = host
        .hub()
        .scoreboard()
        .add_objective(&name, &criteria, display);
    let Some(change) = change else {
        return Err(CommandError::translated(
            "commands.scoreboard.objectives.add.duplicate",
            vec![],
        ));
    };
    announce(host, vec![change]);
    let shown = objective_display(host, &name);
    success(
        host,
        Text::translatable("commands.scoreboard.objectives.add.success", vec![shown]),
        true,
    );
    Ok(host.hub().scoreboard().objectives().count() as i32)
}

fn objectives_remove(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let name = objective_name(context, "objective", host)?;
    let shown = objective_display(host, &name);
    let changes = host.hub().scoreboard().remove_objective(&name);
    announce(host, changes);
    success(
        host,
        Text::translatable("commands.scoreboard.objectives.remove.success", vec![shown]),
        true,
    );
    Ok(host.hub().scoreboard().objectives().count() as i32)
}

fn objectives_setdisplay(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let slot_name = context.string("slot")?;
    let slot = display_slot(&slot_name).unwrap_or(1);
    if context.has("objective") {
        let name = objective_name(context, "objective", host)?;
        let change = host.hub().scoreboard().set_display(slot, Some(&name));
        let Some(change) = change else {
            return Err(CommandError::translated(
                "commands.scoreboard.objectives.display.alreadySet",
                vec![],
            ));
        };
        announce(host, vec![change]);
        let shown = objective_display(host, &name);
        success(
            host,
            Text::translatable(
                "commands.scoreboard.objectives.display.set",
                vec![Text::literal(slot_name), shown],
            ),
            true,
        );
    } else {
        let change = host.hub().scoreboard().set_display(slot, None);
        let Some(change) = change else {
            return Err(CommandError::translated(
                "commands.scoreboard.objectives.display.alreadyEmpty",
                vec![],
            ));
        };
        announce(host, vec![change]);
        success(
            host,
            Text::translatable(
                "commands.scoreboard.objectives.display.cleared",
                vec![Text::literal(slot_name)],
            ),
            true,
        );
    }
    Ok(0)
}

fn objectives_modify(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let name = objective_name(context, "objective", host)?;
    if let Ok(display) = context.text("displayName") {
        let change = host
            .hub()
            .scoreboard()
            .modify_objective(&name, Some(display.clone()), None);
        announce(host, change.into_iter().collect());
        let shown = objective_display(host, &name);
        success(
            host,
            Text::translatable(
                "commands.scoreboard.objectives.modify.displayname",
                vec![Text::literal(name), shown],
            ),
            true,
        );
        return Ok(0);
    }
    let hearts = context.used_literal("hearts");
    let render = if hearts {
        RenderType::Hearts
    } else {
        RenderType::Integer
    };
    let change = host
        .hub()
        .scoreboard()
        .modify_objective(&name, None, Some(render));
    announce(host, change.into_iter().collect());
    let shown = objective_display(host, &name);
    success(
        host,
        Text::translatable(
            "commands.scoreboard.objectives.modify.rendertype",
            vec![shown],
        ),
        true,
    );
    Ok(0)
}

/// `ScoreHolderArgument.getNames`: un nombre, `*` (todos los que tienen puntuación) o un selector.
fn holders(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Vec<String>, CommandError> {
    let found = match context.get(name) {
        Some(ArgValue::String(holder)) if holder == "*" => host.hub().scoreboard().holders(),
        Some(ArgValue::String(holder)) => vec![holder.clone()],
        Some(ArgValue::Selector(selector)) => select(host, selector)
            .into_iter()
            .map(|target| {
                if target.is_player {
                    target.name
                } else {
                    mc_commands::domain::selector::format_uuid(super::uuid_value(target.uuid))
                }
            })
            .collect(),
        _ => Vec::new(),
    };
    if found.is_empty() {
        return Err(CommandError::translated(
            "argument.scoreHolder.empty",
            vec![],
        ));
    }
    Ok(found)
}

fn players_list(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    if context.has("target") {
        let holder = holders(host, context, "target")?.remove(0);
        let scores = host.hub().scoreboard().scores_of(&holder);
        if scores.is_empty() {
            success(
                host,
                Text::translatable(
                    "commands.scoreboard.players.list.entity.empty",
                    vec![Text::literal(holder)],
                ),
                false,
            );
            return Ok(0);
        }
        success(
            host,
            Text::translatable(
                "commands.scoreboard.players.list.entity.success",
                vec![
                    Text::literal(holder),
                    Text::literal(scores.len().to_string()),
                ],
            ),
            false,
        );
        for (objective, value) in &scores {
            let shown = objective_display(host, objective);
            success(
                host,
                Text::translatable(
                    "commands.scoreboard.players.list.entity.entry",
                    vec![shown, Text::literal(value.to_string())],
                ),
                false,
            );
        }
        return ok(scores.len());
    }
    let all = host.hub().scoreboard().holders();
    if all.is_empty() {
        success(
            host,
            Text::key("commands.scoreboard.players.list.empty"),
            false,
        );
        return Ok(0);
    }
    success(
        host,
        Text::translatable(
            "commands.scoreboard.players.list.success",
            vec![Text::literal(all.len().to_string()), super::name_list(&all)],
        ),
        false,
    );
    ok(all.len())
}

fn change_scores(
    host: &mut Host<'_>,
    context: &CommandContext,
    key: &str,
    apply: impl Fn(Option<i32>, i32) -> i32,
) -> CommandResult {
    let targets = holders(host, context, "targets")?;
    let objective = objective_name(context, "objective", host)?;
    let amount = context.int("score")?;
    let mut changes = Vec::new();
    let mut last = 0;
    for holder in &targets {
        let mut board = host.hub().scoreboard();
        let value = apply(board.score(holder, &objective), amount);
        last = value;
        changes.extend(board.set_score(holder, &objective, value));
    }
    announce(host, changes);
    let shown = objective_display(host, &objective);
    let count = Text::literal(targets.len().to_string());
    let amount_text = Text::literal(amount.to_string());
    let message = match (key, targets.len()) {
        ("set", 1) => Text::translatable(
            "commands.scoreboard.players.set.success.single",
            vec![shown, Text::literal(targets[0].clone()), amount_text],
        ),
        ("set", _) => Text::translatable(
            "commands.scoreboard.players.set.success.multiple",
            vec![shown, count, amount_text],
        ),
        (_, 1) => Text::translatable(
            format!("commands.scoreboard.players.{key}.success.single"),
            vec![
                amount_text,
                shown,
                Text::literal(targets[0].clone()),
                Text::literal(last.to_string()),
            ],
        ),
        (_, _) => Text::translatable(
            format!("commands.scoreboard.players.{key}.success.multiple"),
            vec![amount_text, shown, count],
        ),
    };
    success(host, message, true);
    Ok(if targets.len() == 1 {
        last
    } else {
        amount.wrapping_mul(targets.len() as i32)
    })
}

fn players_set(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    change_scores(host, context, "set", |_, amount| amount)
}

fn players_add(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    change_scores(host, context, "add", |current, amount| {
        current.unwrap_or(0).wrapping_add(amount)
    })
}

fn players_remove(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    change_scores(host, context, "remove", |current, amount| {
        current.unwrap_or(0).wrapping_sub(amount)
    })
}

fn players_reset(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = holders(host, context, "targets")?;
    let objective = if context.has("objective") {
        Some(objective_name(context, "objective", host)?)
    } else {
        None
    };
    let changes: Vec<ScoreboardChange> = {
        let mut board = host.hub().scoreboard();
        targets
            .iter()
            .filter_map(|holder| board.reset_score(holder, objective.as_deref()))
            .collect()
    };
    announce(host, changes);
    let message = match (&objective, targets.len()) {
        (Some(objective), 1) => Text::translatable(
            "commands.scoreboard.players.reset.specific.single",
            vec![
                objective_display(host, objective),
                Text::literal(targets[0].clone()),
            ],
        ),
        (Some(objective), count) => Text::translatable(
            "commands.scoreboard.players.reset.specific.multiple",
            vec![
                objective_display(host, objective),
                Text::literal(count.to_string()),
            ],
        ),
        (None, 1) => Text::translatable(
            "commands.scoreboard.players.reset.all.single",
            vec![Text::literal(targets[0].clone())],
        ),
        (None, count) => Text::translatable(
            "commands.scoreboard.players.reset.all.multiple",
            vec![Text::literal(count.to_string())],
        ),
    };
    success(host, message, true);
    ok(targets.len())
}

fn players_get(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let holder = holders(host, context, "target")?.remove(0);
    let objective = objective_name(context, "objective", host)?;
    let value = host.hub().scoreboard().score(&holder, &objective);
    let shown = objective_display(host, &objective);
    let Some(value) = value else {
        return Err(CommandError::translated(
            "commands.scoreboard.players.get.null",
            vec![Text::literal(objective), Text::literal(holder)],
        ));
    };
    success(
        host,
        Text::translatable(
            "commands.scoreboard.players.get.success",
            vec![
                Text::literal(holder),
                Text::literal(value.to_string()),
                shown,
            ],
        ),
        false,
    );
    Ok(value)
}

fn players_enable(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = holders(host, context, "targets")?;
    let objective = objective_name(context, "objective", host)?;
    let is_trigger = host
        .hub()
        .scoreboard()
        .objective(&objective)
        .is_some_and(|candidate| candidate.criteria == "trigger");
    if !is_trigger {
        return Err(CommandError::translated(
            "commands.scoreboard.players.enable.invalid",
            vec![],
        ));
    }
    let mut changes = Vec::new();
    for holder in &targets {
        let mut board = host.hub().scoreboard();
        if board.score(holder, &objective).is_none() {
            changes.extend(board.set_score(holder, &objective, 0));
        }
    }
    if changes.is_empty() {
        return Err(CommandError::translated(
            "commands.scoreboard.players.enable.failed",
            vec![],
        ));
    }
    let count = changes.len();
    announce(host, changes);
    let shown = objective_display(host, &objective);
    let message = if targets.len() == 1 {
        Text::translatable(
            "commands.scoreboard.players.enable.success.single",
            vec![shown, Text::literal(targets[0].clone())],
        )
    } else {
        Text::translatable(
            "commands.scoreboard.players.enable.success.multiple",
            vec![shown, Text::literal(targets.len().to_string())],
        )
    };
    success(host, message, true);
    ok(count)
}

/// `OperationArgument`: `%=` y `/=` por cero no cambian nada (vanilla lanza un error
/// solo con `/=`; aquí ninguno tumba el comando).
fn operate(operation: &str, target: i32, source: i32) -> Result<(i32, i32), CommandError> {
    Ok(match operation {
        "=" => (source, source),
        "+=" => (target.wrapping_add(source), source),
        "-=" => (target.wrapping_sub(source), source),
        "*=" => (target.wrapping_mul(source), source),
        "/=" => {
            if source == 0 {
                return Err(CommandError::translated("arguments.operation.div0", vec![]));
            }
            (target.div_euclid(source), source)
        }
        "%=" => {
            if source == 0 {
                return Err(CommandError::translated("arguments.operation.div0", vec![]));
            }
            (target.rem_euclid(source), source)
        }
        "<" => (target.min(source), source),
        ">" => (target.max(source), source),
        "><" => (source, target),
        _ => {
            return Err(CommandError::translated(
                "arguments.operation.invalid",
                vec![],
            ))
        }
    })
}

fn players_operation(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = holders(host, context, "targets")?;
    let target_objective = objective_name(context, "targetObjective", host)?;
    let operation = context.string("operation")?;
    let sources = holders(host, context, "source")?;
    let source_objective = objective_name(context, "sourceObjective", host)?;
    let mut changes = Vec::new();
    let mut result = 0;
    for target in &targets {
        for source in &sources {
            let mut board = host.hub().scoreboard();
            let current = board.score(target, &target_objective).unwrap_or(0);
            let other = board.score(source, &source_objective).unwrap_or(0);
            let (new_target, new_source) = operate(&operation, current, other)?;
            changes.extend(board.set_score(target, &target_objective, new_target));
            if operation == "><" {
                changes.extend(board.set_score(source, &source_objective, new_source));
            }
            result = new_target;
        }
    }
    announce(host, changes);
    let shown = objective_display(host, &target_objective);
    let message = if targets.len() == 1 {
        Text::translatable(
            "commands.scoreboard.players.operation.success.single",
            vec![
                shown,
                Text::literal(targets[0].clone()),
                Text::literal(result.to_string()),
            ],
        )
    } else {
        Text::translatable(
            "commands.scoreboard.players.operation.success.multiple",
            vec![shown, Text::literal(targets.len().to_string())],
        )
    };
    success(host, message, true);
    Ok(result)
}

fn team_name(host: &Host<'_>, context: &CommandContext) -> Result<String, CommandError> {
    let name = context.string("team")?;
    if host.hub().scoreboard().team(&name).is_none() {
        return Err(CommandError::translated(
            "team.notFound",
            vec![Text::literal(name)],
        ));
    }
    Ok(name)
}

fn team_display(host: &Host<'_>, name: &str) -> Text {
    host.hub()
        .scoreboard()
        .team(name)
        .map(Team::formatted_name)
        .unwrap_or_else(|| Text::literal(name))
}

fn team_list(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    if context.has("team") {
        let name = team_name(host, context)?;
        let members = host
            .hub()
            .scoreboard()
            .team(&name)
            .map(|team| team.members.clone())
            .unwrap_or_default();
        let shown = team_display(host, &name);
        if members.is_empty() {
            success(
                host,
                Text::translatable("commands.team.list.members.empty", vec![shown]),
                false,
            );
        } else {
            success(
                host,
                Text::translatable(
                    "commands.team.list.members.success",
                    vec![
                        shown,
                        Text::literal(members.len().to_string()),
                        super::name_list(&members),
                    ],
                ),
                false,
            );
        }
        return ok(members.len());
    }
    let names: Vec<String> = host
        .hub()
        .scoreboard()
        .teams()
        .map(|team| team.name.clone())
        .collect();
    if names.is_empty() {
        success(host, Text::key("commands.team.list.teams.empty"), false);
        return Ok(0);
    }
    let mut list = Text::empty();
    for (index, name) in names.iter().enumerate() {
        if index > 0 {
            list = list.append(Text::literal(", "));
        }
        list = list.append(team_display(host, name));
    }
    success(
        host,
        Text::translatable(
            "commands.team.list.teams.success",
            vec![Text::literal(names.len().to_string()), list],
        ),
        false,
    );
    ok(names.len())
}

fn team_add(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let name = context.string("team")?;
    let display = context.text("displayName").ok();
    let change = host.hub().scoreboard().add_team(&name, display);
    let Some(change) = change else {
        return Err(CommandError::translated(
            "commands.team.add.duplicate",
            vec![],
        ));
    };
    announce(host, vec![change]);
    let shown = team_display(host, &name);
    success(
        host,
        Text::translatable("commands.team.add.success", vec![shown]),
        true,
    );
    Ok(host.hub().scoreboard().teams().count() as i32)
}

fn team_remove(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let name = team_name(host, context)?;
    let shown = team_display(host, &name);
    let change = host.hub().scoreboard().remove_team(&name);
    announce(host, change.into_iter().collect());
    success(
        host,
        Text::translatable("commands.team.remove.success", vec![shown]),
        true,
    );
    Ok(host.hub().scoreboard().teams().count() as i32)
}

fn team_empty(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let name = team_name(host, context)?;
    let members = host
        .hub()
        .scoreboard()
        .team(&name)
        .map(|team| team.members.clone())
        .unwrap_or_default();
    if members.is_empty() {
        return Err(CommandError::translated(
            "commands.team.empty.unchanged",
            vec![],
        ));
    }
    let changes = host.hub().scoreboard().leave_team(&members);
    announce(host, changes);
    let shown = team_display(host, &name);
    success(
        host,
        Text::translatable(
            "commands.team.empty.success",
            vec![Text::literal(members.len().to_string()), shown],
        ),
        true,
    );
    ok(members.len())
}

fn team_join(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let name = team_name(host, context)?;
    let members = if context.has("members") {
        holders(host, context, "members")?
    } else {
        vec![super::source_player(host)?.name]
    };
    let changes = host.hub().scoreboard().join_team(&name, &members);
    announce(host, changes);
    let shown = team_display(host, &name);
    let message = if members.len() == 1 {
        Text::translatable(
            "commands.team.join.success.single",
            vec![Text::literal(members[0].clone()), shown],
        )
    } else {
        Text::translatable(
            "commands.team.join.success.multiple",
            vec![Text::literal(members.len().to_string()), shown],
        )
    };
    success(host, message, true);
    ok(members.len())
}

fn team_leave(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let members = holders(host, context, "members")?;
    let changes = host.hub().scoreboard().leave_team(&members);
    announce(host, changes);
    let message = if members.len() == 1 {
        Text::translatable(
            "commands.team.leave.success.single",
            vec![Text::literal(members[0].clone())],
        )
    } else {
        Text::translatable(
            "commands.team.leave.success.multiple",
            vec![Text::literal(members.len().to_string())],
        )
    };
    success(host, message, true);
    ok(members.len())
}

fn option_index(names: &[&str], value: &str) -> u8 {
    names.iter().position(|name| *name == value).unwrap_or(0) as u8
}

fn team_modify(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let name = team_name(host, context)?;
    let option = context
        .path
        .get(3)
        .map_or("", |(_, start, end)| &context.input[*start..*end])
        .to_owned();
    let value = context
        .path
        .last()
        .map_or("", |(_, start, end)| &context.input[*start..*end])
        .to_owned();
    let current = host.hub().scoreboard().team(&name).cloned();
    let Some(current) = current else {
        return Err(CommandError::translated(
            "team.notFound",
            vec![Text::literal(name)],
        ));
    };
    let shown = team_display(host, &name);
    let (unchanged, message): (Option<&str>, Text) = match option.as_str() {
        "displayName" => {
            let display = context.text("displayName")?;
            let same = current.display_name == display;
            host.hub()
                .scoreboard()
                .modify_team(&name, |team| team.display_name = display);
            (
                same.then_some("commands.team.option.name.unchanged"),
                Text::translatable("commands.team.option.name.success", vec![shown]),
            )
        }
        "color" => {
            let color_name = context.string("value")?;
            let color = color_index(&color_name);
            let same = current.color == color;
            host.hub()
                .scoreboard()
                .modify_team(&name, |team| team.color = color);
            let message = match color {
                Some(index) => Text::translatable(
                    "commands.team.option.color.success",
                    vec![shown, Text::literal(NAMED_COLORS[usize::from(index)])],
                ),
                None => Text::translatable("commands.team.option.color.clear.success", vec![shown]),
            };
            (
                same.then_some("commands.team.option.color.unchanged"),
                message,
            )
        }
        "friendlyFire" => {
            let allowed = context.bool("allowed")?;
            let same = current.friendly_fire == allowed;
            host.hub()
                .scoreboard()
                .modify_team(&name, |team| team.friendly_fire = allowed);
            let (unchanged, key) = if allowed {
                (
                    "commands.team.option.friendlyfire.alreadyEnabled",
                    "commands.team.option.friendlyfire.enabled",
                )
            } else {
                (
                    "commands.team.option.friendlyfire.alreadyDisabled",
                    "commands.team.option.friendlyfire.disabled",
                )
            };
            (
                same.then_some(unchanged),
                Text::translatable(key, vec![shown]),
            )
        }
        "seeFriendlyInvisibles" => {
            let allowed = context.bool("allowed")?;
            let same = current.see_friendly_invisibles == allowed;
            host.hub()
                .scoreboard()
                .modify_team(&name, |team| team.see_friendly_invisibles = allowed);
            let (unchanged, key) = if allowed {
                (
                    "commands.team.option.seeFriendlyInvisibles.alreadyEnabled",
                    "commands.team.option.seeFriendlyInvisibles.enabled",
                )
            } else {
                (
                    "commands.team.option.seeFriendlyInvisibles.alreadyDisabled",
                    "commands.team.option.seeFriendlyInvisibles.disabled",
                )
            };
            (
                same.then_some(unchanged),
                Text::translatable(key, vec![shown]),
            )
        }
        "nametagVisibility" | "deathMessageVisibility" | "collisionRule" => {
            let names: &[&str] = if option == "collisionRule" {
                &COLLISION_NAMES
            } else {
                &VISIBILITY_NAMES
            };
            let index = option_index(names, &value);
            let previous = match option.as_str() {
                "nametagVisibility" => current.name_tag_visibility,
                "deathMessageVisibility" => current.death_message_visibility,
                _ => current.collision_rule,
            };
            let field = option.clone();
            host.hub()
                .scoreboard()
                .modify_team(&name, |team| match field.as_str() {
                    "nametagVisibility" => team.name_tag_visibility = index,
                    "deathMessageVisibility" => team.death_message_visibility = index,
                    _ => team.collision_rule = index,
                });
            let kind = if option == "collisionRule" {
                "collision"
            } else {
                "visibility"
            };
            (
                (previous == index).then_some(match option.as_str() {
                    "nametagVisibility" => "commands.team.option.nametagVisibility.unchanged",
                    "deathMessageVisibility" => {
                        "commands.team.option.deathMessageVisibility.unchanged"
                    }
                    _ => "commands.team.option.collisionRule.unchanged",
                }),
                Text::translatable(
                    format!("commands.team.option.{option}.success"),
                    vec![shown, Text::key(format!("team.{kind}.{value}"))],
                ),
            )
        }
        "prefix" => {
            let prefix = context.text("prefix")?;
            host.hub()
                .scoreboard()
                .modify_team(&name, |team| team.prefix = prefix.clone());
            (
                None,
                Text::translatable("commands.team.option.prefix.success", vec![prefix]),
            )
        }
        "suffix" => {
            let suffix = context.text("suffix")?;
            host.hub()
                .scoreboard()
                .modify_team(&name, |team| team.suffix = suffix.clone());
            (
                None,
                Text::translatable("commands.team.option.suffix.success", vec![suffix]),
            )
        }
        _ => return Err(CommandError::translated("command.unknown.argument", vec![])),
    };
    if let Some(key) = unchanged {
        return Err(CommandError::translated(key, vec![]));
    }
    let updated = host.hub().scoreboard().team(&name).cloned();
    if let Some(team) = updated {
        announce(host, vec![ScoreboardChange::TeamUpdated(team)]);
    }
    success(host, message, true);
    Ok(0)
}
