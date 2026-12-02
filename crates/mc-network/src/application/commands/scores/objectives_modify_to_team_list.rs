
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
