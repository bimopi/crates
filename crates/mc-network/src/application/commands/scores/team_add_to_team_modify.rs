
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
