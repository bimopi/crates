
fn origin(host: &Host<'_>) -> SelectorOrigin {
    let source = host.source();
    SelectorOrigin {
        entity: source.entity_id,
        x: source.pose.x,
        y: source.pose.y,
        z: source.pose.z,
        seed: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |elapsed| elapsed.as_nanos() as u64),
    }
}

/// Resuelve un selector a entidades (jugadores y criaturas).
pub fn select(host: &Host<'_>, selector: &EntitySelector) -> Vec<Target> {
    let pool = candidates(host, selector.includes_entities);
    let candidates: Vec<Candidate> = pool
        .iter()
        .map(|(candidate, _)| candidate.clone())
        .collect();
    selector
        .select(&candidates, &origin(host))
        .into_iter()
        .map(|index| pool[index].1.clone())
        .collect()
}

/// `EntityArgument.getPlayers`: al menos un jugador o error.
pub fn players(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Vec<Target>, CommandError> {
    let selector = context.selector(name)?;
    let found: Vec<Target> = select(host, selector)
        .into_iter()
        .filter(|target| target.is_player)
        .collect();
    if found.is_empty() {
        return Err(CommandError::translated(
            "argument.entity.notfound.player",
            vec![],
        ));
    }
    Ok(found)
}

/// `EntityArgument.getPlayer`.
pub fn player(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Target, CommandError> {
    players(host, context, name).map(|mut found| found.remove(0))
}

/// `EntityArgument.getEntities`.
pub fn entities(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Vec<Target>, CommandError> {
    let selector = context.selector(name)?;
    let found = select(host, selector);
    if found.is_empty() {
        return Err(CommandError::translated(
            "argument.entity.notfound.entity",
            vec![],
        ));
    }
    Ok(found)
}

/// `EntityArgument.getEntity`.
pub fn entity(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Target, CommandError> {
    entities(host, context, name).map(|mut found| found.remove(0))
}

/// El jugador que ejecuta, si lo es (`CommandSourceStack.getPlayerOrException`).
pub fn source_player(host: &Host<'_>) -> Result<Target, CommandError> {
    let source = host.source();
    let Some(entity_id) = source.entity_id else {
        return Err(CommandError::translated(
            "permissions.requires.player",
            vec![],
        ));
    };
    Ok(Target {
        entity_id,
        uuid: source.uuid.unwrap_or(Uuid::from_u128(0)),
        name: source.name.clone(),
        is_player: true,
        entity_type: "minecraft:player".to_owned(),
        x: source.pose.x,
        y: source.pose.y,
        z: source.pose.z,
        yaw: source.pose.yaw,
        pitch: source.pose.pitch,
    })
}

/// Perfil (nombre y UUID) de un argumento `game_profile`: un selector de jugadores
/// conectados o un nombre, conectado o no (en modo offline el UUID sale del nombre).
pub fn profiles(
    host: &Host<'_>,
    context: &CommandContext,
    name: &str,
) -> Result<Vec<(String, Uuid)>, CommandError> {
    match context.get(name) {
        Some(ArgValue::Selector(selector)) => {
            let found: Vec<(String, Uuid)> = select(host, selector)
                .into_iter()
                .filter(|target| target.is_player)
                .map(|target| (target.name, target.uuid))
                .collect();
            if found.is_empty() {
                return Err(CommandError::translated("argument.player.unknown", vec![]));
            }
            Ok(found)
        }
        Some(ArgValue::String(player_name)) => {
            if let Some(info) = host.hub().player_by_name(player_name) {
                return Ok(vec![(info.name, info.uuid)]);
            }
            if !crate::domain::is_valid_player_name(player_name) {
                return Err(CommandError::translated("argument.player.unknown", vec![]));
            }
            Ok(vec![(player_name.clone(), offline_uuid(player_name))])
        }
        _ => Err(CommandError::translated("argument.player.unknown", vec![])),
    }
}

/// `UUIDUtil.createOfflinePlayerUUID`.
pub fn offline_uuid(name: &str) -> Uuid {
    let digest = md5::compute(format!("OfflinePlayer:{name}"));
    Uuid::name_based(digest.0)
}

/// Nombres para listar (`ComponentUtils.formatList`): "a, b y c" en el idioma del cliente.
pub fn name_list(names: &[String]) -> Text {
    let mut text = Text::empty();
    for (index, name) in names.iter().enumerate() {
        if index > 0 {
            text = text.append(Text::literal(", "));
        }
        text = text.append(Text::literal(name.clone()));
    }
    text
}

/// Texto de "uno" o "varios" objetivos, como hacen casi todos los comandos de vanilla:
/// `<base>.single` con el nombre o `<base>.multiple` con la cuenta.
pub fn single_or_multiple(base: &str, targets: &[Target], extra_before: Vec<Text>) -> Text {
    let mut args = extra_before;
    if targets.len() == 1 {
        args.push(Text::literal(targets[0].name.clone()));
        Text::translatable(format!("{base}.single"), args)
    } else {
        args.push(Text::literal(targets.len().to_string()));
        Text::translatable(format!("{base}.multiple"), args)
    }
}

/// Sugerencias de nombres conectados, para los nodos que piden al servidor.
pub fn online_names(host: &Host<'_>) -> Vec<String> {
    host.online()
        .into_iter()
        .map(|player| player.name)
        .collect()
}

/// Comprueba que el resultado de un comando cuente como éxito.
pub fn ok(count: usize) -> CommandResult {
    Ok(i32::try_from(count).unwrap_or(i32::MAX))
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;

/// ¿El paquete describe el mundo de una dimensión (bloques, luz, entidades)? Entonces
/// solo va a los jugadores de esa dimensión. Los demás (chat, lista, marcadores,
/// títulos, barras de jefe, hora, dificultad) van a todos los jugadores.
pub fn world_scoped(packet: &ClientboundPacket) -> bool {
    !matches!(
        packet,
        ClientboundPacket::Server(_)
            | ClientboundPacket::SystemChat { .. }
            | ClientboundPacket::PlayerInfoAdd { .. }
            | ClientboundPacket::PlayerInfoRemove { .. }
            | ClientboundPacket::SetTime { .. }
            | ClientboundPacket::ChangeDifficulty { .. }
    )
}
