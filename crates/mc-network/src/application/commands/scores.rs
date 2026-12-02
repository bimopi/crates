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
include!("scores/objectives_modify_to_team_list.rs");
include!("scores/team_add_to_team_modify.rs");
