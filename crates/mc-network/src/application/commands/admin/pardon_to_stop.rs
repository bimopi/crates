
fn pardon(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = profiles(host, context, "targets")?;
    let mut count = 0;
    for (name, _) in targets {
        if host.hub().access().pardon_player(&name).is_some() {
            count += 1;
            success(
                host,
                Text::translatable("commands.pardon.success", vec![Text::literal(name)]),
                true,
            );
        }
    }
    if count == 0 {
        return Err(CommandError::translated("commands.pardon.failed", vec![]));
    }
    host.hub().save_access();
    Ok(count)
}

fn pardon_ip(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let ip = context.string("target")?;
    if ip.parse::<std::net::IpAddr>().is_err() {
        return Err(CommandError::translated(
            "commands.pardonip.invalid",
            vec![],
        ));
    }
    if !host.hub().access().pardon_ip(&ip) {
        return Err(CommandError::translated("commands.pardonip.failed", vec![]));
    }
    host.hub().save_access();
    success(
        host,
        Text::translatable("commands.pardonip.success", vec![Text::literal(ip)]),
        true,
    );
    Ok(1)
}

fn refresh(host: &mut Host<'_>, name: &str) {
    if let Some(player) = host.hub().player_by_name(name) {
        order(host, player.entity_id, PlayerOrder::RefreshPermissions);
    }
}

fn op(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = profiles(host, context, "targets")?;
    let mut count = 0;
    for (name, uuid) in targets {
        if host.hub().op(NameAndId {
            uuid: uuid_value(uuid),
            name: name.clone(),
        }) {
            count += 1;
            refresh(host, &name);
            success(
                host,
                Text::translatable("commands.op.success", vec![Text::literal(name)]),
                true,
            );
        }
    }
    if count == 0 {
        return Err(CommandError::translated("commands.op.failed", vec![]));
    }
    Ok(count)
}

fn deop(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = profiles(host, context, "targets")?;
    let mut count = 0;
    for (name, uuid) in targets {
        if host.hub().access().remove_op(uuid_value(uuid)) {
            count += 1;
            refresh(host, &name);
            success(
                host,
                Text::translatable("commands.deop.success", vec![Text::literal(name)]),
                true,
            );
        }
    }
    if count == 0 {
        return Err(CommandError::translated("commands.deop.failed", vec![]));
    }
    host.hub().save_access();
    Ok(count)
}

/// Con `enforce-whitelist`, quien no esté en la lista sale (`kickUnlistedPlayers`).
fn kick_unlisted(host: &mut Host<'_>) {
    if !host.hub().config.enforce_whitelist || !host.hub().whitelist_enabled() {
        return;
    }
    let players = host.hub().players();
    for player in players {
        let allowed = {
            let access = host.hub().access();
            access.is_whitelisted(uuid_value(player.uuid), &player.name)
                || access.op(uuid_value(player.uuid)).is_some()
        };
        if !allowed {
            order(
                host,
                player.entity_id,
                PlayerOrder::Kick(Text::key("multiplayer.disconnect.not_whitelisted")),
            );
        }
    }
}

fn whitelist_on(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    if host.hub().whitelist_enabled() {
        return Err(CommandError::translated(
            "commands.whitelist.alreadyOn",
            vec![],
        ));
    }
    host.hub().set_whitelist_enabled(true);
    success(host, Text::key("commands.whitelist.enabled"), true);
    kick_unlisted(host);
    Ok(1)
}

fn whitelist_off(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    if !host.hub().whitelist_enabled() {
        return Err(CommandError::translated(
            "commands.whitelist.alreadyOff",
            vec![],
        ));
    }
    host.hub().set_whitelist_enabled(false);
    success(host, Text::key("commands.whitelist.disabled"), true);
    Ok(1)
}

fn whitelist_list(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    let names: Vec<String> = host
        .hub()
        .access()
        .whitelist
        .iter()
        .map(|entry| entry.name.clone())
        .collect();
    if names.is_empty() {
        success(host, Text::key("commands.whitelist.none"), false);
    } else {
        success(
            host,
            Text::translatable(
                "commands.whitelist.list",
                vec![
                    Text::literal(names.len().to_string()),
                    Text::literal(names.join(", ")),
                ],
            ),
            false,
        );
    }
    ok(names.len())
}

fn whitelist_add(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = profiles(host, context, "targets")?;
    let mut count = 0;
    for (name, uuid) in targets {
        if host.hub().access().add_whitelist(NameAndId {
            uuid: uuid_value(uuid),
            name: name.clone(),
        }) {
            count += 1;
            success(
                host,
                Text::translatable("commands.whitelist.add.success", vec![Text::literal(name)]),
                true,
            );
        }
    }
    if count == 0 {
        return Err(CommandError::translated(
            "commands.whitelist.add.failed",
            vec![],
        ));
    }
    host.hub().save_access();
    Ok(count)
}

fn whitelist_remove(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = profiles(host, context, "targets")?;
    let mut count = 0;
    for (name, _) in targets {
        if host.hub().access().remove_whitelist(&name).is_some() {
            count += 1;
            success(
                host,
                Text::translatable(
                    "commands.whitelist.remove.success",
                    vec![Text::literal(name)],
                ),
                true,
            );
        }
    }
    if count == 0 {
        return Err(CommandError::translated(
            "commands.whitelist.remove.failed",
            vec![],
        ));
    }
    host.hub().save_access();
    kick_unlisted(host);
    Ok(count)
}

fn whitelist_reload(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    host.hub().reload_access();
    success(host, Text::key("commands.whitelist.reloaded"), true);
    kick_unlisted(host);
    Ok(1)
}

fn save_all(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let flush = context.used_literal("flush");
    success(host, Text::key("commands.save.saving"), false);
    if host.hub().save_now(flush) {
        success(host, Text::key("commands.save.success"), true);
        Ok(1)
    } else {
        Err(CommandError::translated("commands.save.failed", vec![]))
    }
}

fn save_off(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    if host.hub().set_saving_disabled(true) {
        return Err(CommandError::translated("commands.save.alreadyOff", vec![]));
    }
    success(host, Text::key("commands.save.disabled"), true);
    Ok(1)
}

fn save_on(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    if !host.hub().set_saving_disabled(false) {
        return Err(CommandError::translated("commands.save.alreadyOn", vec![]));
    }
    success(host, Text::key("commands.save.enabled"), true);
    Ok(1)
}

fn stop(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    success(host, Text::key("commands.stop.stopping"), true);
    host.hub().request_stop();
    Ok(1)
}
