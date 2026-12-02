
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
