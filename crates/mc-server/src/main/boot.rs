
fn resolve_world_seed(properties: &server_properties::ServerProperties, world_root: &Path) -> i64 {
    if properties.level_seed.trim().is_empty() {
        level_dat::read_world_seed(world_root).unwrap_or_else(level_dat::random_seed)
    } else {
        properties.seed(0)
    }
}

fn boot() -> std::io::Result<Boot> {
    let log_file = server_log::init(Path::new("logs"))
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "solo consola".to_owned());
    let properties =
        server_properties::ServerProperties::load(&PathBuf::from("server.properties"))?;
    properties.validate_compatibility_options()?;
    if properties.online_mode {
        server_log::warn(
            "online-mode=true todavía no está disponible (no hay sesión de Mojang): el servidor sigue en modo offline",
        );
    }
    let game_version = GameVersion::from_name(&properties.server_version).ok_or_else(|| {
        let supported = GameVersion::SUPPORTED
            .iter()
            .map(|version| version.name)
            .collect::<Vec<_>>()
            .join(", ");
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "versión {} no disponible; las versiones compiladas son: {supported}",
                properties.server_version,
            ),
        )
    })?;
    let host = if properties.server_ip.is_empty() {
        "0.0.0.0".to_owned()
    } else {
        properties.server_ip.clone()
    };
    let address = (host.clone(), properties.server_port);
    let data_root = match game_data_dir_for(game_version.name) {
        Some(dir) => dir,
        None => {
            server_log::error(
                "No encuentro los datos del juego. Define MC_DATA_DIR con la carpeta \
                 `data/minecraft` de tu copia, o ponla en `data/minecraft` junto al proyecto.",
            );
            std::process::exit(1);
        }
    };
    let data_root_text = data_root.display().to_string();
    let explicit_world = std::env::var_os("MC_WORLD_FILE").map(PathBuf::from);
    let world_root = if let Some(path) = &explicit_world {
        path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf()
    } else {
        PathBuf::from(&properties.level_name)
    };
    if world_root.as_os_str().is_empty() {
        return Err(std::io::Error::other("level-name no puede estar vacío"));
    }
    if explicit_world.is_some()
        && !world_root.join("dimensions/minecraft").try_exists()?
        && ["region", "DIM-1", "DIM1"].iter().any(|name| world_root.join(name).exists())
    {
        return Err(std::io::Error::other("MC_WORLD_FILE apunta al diseño antiguo; desactívalo para migrar el guardado predeterminado"));
    }
    // `level-seed` manda; si está vacío se usa la guardada en el mundo y, si es nuevo,
    // una aleatoria (antes siempre salía la misma constante).
    let seed = resolve_world_seed(&properties, &world_root);
    world_layout::prepare(&world_root, explicit_world.is_none().then_some(Path::new(".")))?;
    let _world_lock = world_layout::lock(&world_root)?;
    level_dat::ensure_world_gen_settings(&world_root, seed)?;
    let world_path = explicit_world.unwrap_or_else(|| world_root.join("world-overrides.txt"));
    let rules_path = std::env::var_os("MC_GAMERULES_FILE").map_or_else(
        || world_root.join("data/minecraft/game_rules.dat"), PathBuf::from,
    );
    // Vive lo que el proceso: lo comparten las sesiones Java y la puerta Bedrock.
    let catalog: &'static RegistryCatalog = Box::leak(Box::new(load_catalog(&data_root)?));
    // Botín de bloques de vanilla. Si el data pack no lo trae, cada bloque suelta su objeto.
    let mut loot = None;
    let block_drops = match loot_drops::LootBlockDrops::load(&data_root) {
        Ok((drops, summary)) => {
            loot = Some((summary.tables, summary.block_states));
            for error in &summary.errors {
                server_log::warn(&format!("tabla de botín ignorada: {error}"));
            }
            Some(std::sync::Arc::new(drops))
        }
        Err(error) => {
            server_log::warn(&format!("sin tablas de botín ({error}); cada bloque suelta su propio objeto"));
            None
        }
    };
    // Fase 6: recetas, encantamientos, logros y entidades de bloque (cofres, hornos...).
    let block_entities_path = std::env::var_os("MC_BLOCK_ENTITIES_FILE").map_or_else(
        || world_root.join("data/crate/block-entities.txt"), PathBuf::from,
    );
    let progress_dir = std::env::var_os("MC_PROGRESS_DIR").map_or_else(
        || world_root.join("players/data"), PathBuf::from,
    );
    let mut gameplay = Gameplay::load(&data_root, catalog, Some(block_entities_path), Some(progress_dir));
    if let Some(drops) = &block_drops {
        gameplay = gameplay.with_chest_loot(Box::new(loot_drops::ChestLoot(drops.clone())));
    }
    let block_entity_count = gameplay
        .block_entities
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    let content = format!(
        "{} recetas · {} encantamientos · {} logros · {block_entity_count} entidades de bloque",
        gameplay.recipes.len(),
        gameplay.enchantments.defs.len(),
        gameplay.advancements.len(),
    );
    for error in &gameplay.errors {
        server_log::warn(&format!("dato ignorado: {error}"));
    }
    // Vive lo que el proceso: el guardado de `/save-all` también escribe sus entidades.
    let gameplay: &'static Gameplay = Box::leak(Box::new(gameplay));
    let block_drops_leaked: Option<&'static loot_drops::LootBlockDrops> = block_drops.map(|drops| {
        let leaked: &'static Arc<loot_drops::LootBlockDrops> = Box::leak(Box::new(drops));
        &**leaked
    });
    let entity_drops: Option<&'static dyn mc_network::ports::EntityDrops> =
        block_drops_leaked.map(|drops| drops as &dyn mc_network::ports::EntityDrops);
    let block_drops: Option<&'static dyn mc_network::ports::BlockDrops> =
        block_drops_leaked.map(|drops| drops as &dyn mc_network::ports::BlockDrops);
    let blocks = match BlockRegistry::load(&data_root.join("blocks.json")) {
        Ok(blocks) => Some(Arc::new(blocks)),
        Err(error) => {
            server_log::warn(&format!("sin registro de bloques ({error}): /setblock, /fill y /clone no funcionarán"));
            None
        }
    };
    // Un mundo y un difusor por dimensión: overworld, Nether y End.
    let (mut loaded, world_reports) = dimension_worlds::load_all_with_regions(&world_path)?;
    // `level.dat` manda sobre la hora: lo guarda también el servidor oficial al cerrar.
    if let Some(info) = level_dat::load(&world_root)? {
        let (difficulty, weather) = (loaded[0].difficulty(), loaded[0].weather());
        loaded[0].restore_settings(info.time, difficulty, weather);
    }
    // Entidades de bloque guardadas en los `.mca` de cada dimensión: se añaden las que
    // `block-entities.txt` no tenga, sin pisar lo que Crate ya conoce.
    for dimension in Dimension::ALL {
        let imported_entities = anvil::import_block_entities(&dimension_worlds::region_dir(&world_root, dimension))?;
        if imported_entities.is_empty() {
            continue;
        }
        let mut map = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
        let mut added = 0;
        for (position, entity) in imported_entities {
            if map.get(dimension, position).is_none() {
                map.insert(dimension, position, entity);
                added += 1;
            }
        }
        if added > 0 {
            map.mark_dirty();
            println!("{}: {added} entidades de bloque importadas de Anvil (.mca)", dimension.key());
        }
    }
    let stored_rules = if rules_path.extension().is_some_and(|ext| ext == "dat") {
        match mc_network::adapters::game_rules_file::load(&rules_path) {
            Ok(rules) => Some(rules),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match std::fs::read_to_string(world_root.join("data/crate/world-gamerules.txt")) {
                    Ok(text) => Some(GameRules::from_text(&text)),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                    Err(error) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        }
    } else {
        match std::fs::read_to_string(&rules_path) {
            Ok(text) => Some(GameRules::from_text(&text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        }
    };
    for world in &mut loaded {
        if let Some(rules) = &stored_rules {
            world.restore_game_rules(rules.clone());
        }
        // Como `forceDifficulty`: manda la dificultad de server.properties.
        world.set_difficulty(properties.difficulty_id());
        // Los diez pilares del dragón salen de esta semilla. Sin ella los cristales
        // no coincidirían con la obsidiana ya generada.
        world.set_world_seed(seed);
    }
    // Los mundos viven lo que el proceso: así el guardado de `/save-all` puede verlos.
    let dimensions: &'static Dimensions<LocalChat> = Box::leak(Box::new(Dimensions::new(
        loaded,
        [LocalChat::default(), LocalChat::default(), LocalChat::default()],
    )));
    let world = dimensions.world(Dimension::Overworld);
    // La consola y RCON hablan con todos los jugadores, estén en la dimensión que estén.
    let chat: &'static AllDimensions<'static, LocalChat> = Box::leak(Box::new(AllDimensions(dimensions)));
    // Borde, protección del spawn y distancia de simulación de `server.properties`.
    let rules = WorldRules {
        border: WorldBorder::with_max_world_size(properties.max_world_size),
        spawn_protection: properties.spawn_protection,
        simulation_distance: properties.simulation_distance,
        view_distance: properties.view_distance,
        ..WorldRules::default()
    };
    let level_base: &'static LevelInfo = Box::leak(Box::new(LevelInfo {
        level_name: properties.level_name.clone(),
        game_type: match properties.gamemode.as_str() {
            "creative" => 1,
            "adventure" => 2,
            "spectator" => 3,
            _ => 0,
        },
        difficulty: 0,
        time: 0,
        spawn: (0, mc_network::domain::terrain::spawn_height(), 0),
    }));
    let players: &'static InMemoryPlayers = Box::leak(Box::new(InMemoryPlayers::default()));
    for dimension in Dimension::ALL {
        dimensions
            .world(dimension)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .reassign_entity_ids(|| players.allocate_entity_id());
    }
    let (players_dir, legacy_players) = if let Some(path) = std::env::var_os("MC_PLAYERS_FILE") {
        let path = PathBuf::from(path);
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
        (dir, Some(path))
    } else {
        world_layout::migrate_player_positions(&world_root, Path::new("players.txt"))?;
        (world_root.join("players/data"), Some(world_root.join("players/data/players.txt")))
    };
    let positions: &'static PlayerPositions =
        Box::leak(Box::new(PlayerPositions::new(players_dir, legacy_players)?));
    let mut hub = ServerHub::new(ServerConfig {
        motd: properties.motd.clone(),
        max_players: properties.max_players,
        seed,
        op_permission_level: properties.op_permission_level,
        enforce_whitelist: properties.enforce_whitelist,
        hide_online_players: properties.hide_online_players,
        broadcast_console_to_ops: properties.broadcast_console_to_ops,
        broadcast_rcon_to_ops: properties.broadcast_rcon_to_ops,
        spawn_protection: properties.spawn_protection,
        movement_check: properties.player_movement_check,
        brand: properties.server_brand(),
    })
    .with_access_store(Box::new(JsonAccessStore::new(".")))
    .with_whitelist(properties.white_list)
    .with_default_game_mode(properties.gamemode_id());
    if let Some(blocks) = blocks {
        hub = hub.with_blocks(blocks);
    }
    {
        let world_path = world_path.clone();
        let rules_path = rules_path.clone();
        hub.set_saver(Box::new(move |_flush| {
            let saved = save_world(dimensions, &world_path, &rules_path, level_base, gameplay, false);
            gameplay.save_block_entities();
            saved
        }));
    }
    Ok(Boot {
        properties,
        game_version,
        host,
        address,
        seed,
        data_root,
        world_path: world_path.clone(),
        rules_path,
        catalog,
        gameplay,
        block_drops,
        entity_drops,
        dimensions,
        world,
        chat,
        rules,
        level_base,
        players,
        positions,
        hub,
        card: server_log::Card {
            log_file,
            data_root: data_root_text,
            world_file: world_path.display().to_string(),
            seed,
            loot: match loot {
                Some((tables, states)) => format!("{tables} tablas · {states} estados de bloque"),
                None => "sin tablas · cada bloque suelta su objeto".to_owned(),
            },
            content,
            address: String::new(),
            version: game_version.name.to_owned(),
            protocol: format!(
                "{} registros · {} grupos de tags",
                catalog.registries.len(),
                catalog.tags.len()
            ),
            brand: String::new(),
            worlds: world_reports
                .into_iter()
                .map(|world| server_log::WorldLine {
                    name: match world.dimension {
                        Dimension::Overworld => "overworld",
                        Dimension::Nether => "nether",
                        Dimension::End => "end",
                    },
                    edits: world.edits,
                    from_text: world.from_text,
                    imported: world.imported,
                })
                .collect(),
        },
    })
}

#[cfg(test)]
mod seed_resolution_tests {
    use super::*;

    #[test]
    fn empty_folders_get_distinct_random_seeds_and_existing_world_keeps_its_seed() {
        let base = std::env::temp_dir().join(format!("crate-boot-seed-{}", std::process::id()));
        let world_a = base.join("a/world");
        let world_b = base.join("b/world");
        let _ = std::fs::remove_dir_all(&base);

        let empty_props = server_properties::ServerProperties::default();
        let seed_a = resolve_world_seed(&empty_props, &world_a);
        let seed_b = resolve_world_seed(&empty_props, &world_b);
        assert_ne!(seed_a, seed_b);

        level_dat::ensure_world_gen_settings(&world_a, seed_a).expect("settings");
        assert_eq!(resolve_world_seed(&empty_props, &world_a), seed_a);

        let custom = server_properties::ServerProperties {
            level_seed: "4242".to_owned(),
            ..server_properties::ServerProperties::default()
        };
        assert_eq!(resolve_world_seed(&custom, &world_a), 4242);

        let _ = std::fs::remove_dir_all(&base);
    }
}
