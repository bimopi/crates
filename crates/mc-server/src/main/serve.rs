
fn serve(boot: Boot) -> std::io::Result<()> {
    let Boot {
        properties,
        game_version,
        host,
        address,
        seed,
        data_root,
        world_path,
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
        mut card,
    } = boot;
    let listener = TcpListener::bind((address.0.as_str(), address.1))?;
    // Clientes Java 26.2 y 26.1 traducidos en el transporte (fase 10).
    let java_compatibility = JavaCompatibility {
        enabled: properties.enable_java_compatibility,
    };
    if java_compatibility.enabled {
        server_log::info(&format!("compatibilidad Java: se traducen clientes 26.2 y 26.1 a {}", game_version.name));
    }
    let status: &'static StaticStatus = Box::leak(Box::new(StaticStatus::new(ServerStatus {
        description: properties.motd.clone(),
        favicon: favicon(Path::new("server-icon.png")),
        players: Some(Players {
            max: properties.max_players,
            online: 0,
            sample: Vec::new(),
        }),
        version: Some(Version {
            name: game_version.name.to_owned(),
            protocol: game_version.protocol,
        }),
        enforces_secure_chat: false,
    })));
    let encoder: &'static StdJsonEncoder = Box::leak(Box::new(StdJsonEncoder));
    let profiles: &'static OfflineProfiles = Box::leak(Box::new(OfflineProfiles));
    card.address = format!("{}:{}", address.0, address.1);
    card.brand = mode_line(&properties, &hub.config.brand);
    server_log::announce(&card);
    if !shutdown::install() {
        server_log::warn("aviso: no se pudo registrar el cierre con Ctrl+C");
    }
    // La consola: un hilo suelto lee la entrada (bloquea) y la pasa por un canal.
    let (console_tx, console_rx) = channel::<String>();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if console_tx.send(line).is_err() {
                break;
            }
        }
    });
    // Puerta Bedrock (fase 10): RakNet por UDP y NetherNet por TCP, en el mismo puerto.
    // El login de NetherNet arranca una sesión Java con el puente delante.
    let (bedrock, nethernet_config) = if properties.enable_bedrock_compatibility {
        let config = GatewayConfig::new(
            "Crate",
            properties.max_players,
            properties.bedrock_port,
            game_version.name,
        )
        .with_world(seed, properties.difficulty_id(), "world");
        // En la misma dirección que el servidor Java (`server-ip`).
        let bedrock_address = std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), properties.bedrock_port))
            .ok()
            .and_then(|mut addresses| addresses.next())
            .unwrap_or_else(|| std::net::SocketAddr::from(([0, 0, 0, 0], properties.bedrock_port)));
        let udp = match BedrockGateway::bind(bedrock_address, config.clone()) {
            Ok(gateway) => {
                server_log::info(&format!(
                    "puerta Bedrock en UDP {host}:{}: acepta la conexión y el login, pero aún no traduce el mundo",
                    properties.bedrock_port
                ));
                Some(gateway)
            }
            Err(error) => {
                server_log::error(&format!("no se pudo abrir la puerta Bedrock en UDP {}: {error}", properties.bedrock_port));
                None
            }
        };
        (udp, Some((bedrock_address, config)))
    } else {
        (None, None)
    };

    // El hub vive lo que el proceso: los ganchos de comandos le mandan órdenes a las
    // sesiones desde cualquier hilo.
    let hub: &'static ServerHub = Box::leak(Box::new(hub));
    hub.set_hooks(std::sync::Arc::new(GameHooks::new(hub, &gameplay.enchantments)));
    // Sin jars en plugins/ o mods/ el bus no tiene oyentes y el tic no cruza a Java.
    let plugins: &'static PluginBus = Box::leak(Box::new(PluginBus::new()));

    if !properties.vanilla && !properties.paper && !properties.fabric {
        server_log::info("vanilla, paper y fabric están en false: el mundo sigue y la marca no dice vanilla");
    }
    let plugin_report = mc_plugins::scan_dirs(
        Path::new("plugins"),
        Path::new("mods"),
        properties.paper,
        properties.fabric,
    );
    for line in plugin_report.lines() {
        server_log::info(&line);
    }
    if plugin_report.accepted().next().is_some() {
        server_log::warn(
            "hay jars compatibles, pero la fachada Java (paper-api y Fabric API sin Mixin) todavía no arranca una JVM: el bus de Rust sí está activo",
        );
    }
    // Arranca la sesión Java de cada jugador Bedrock con el puente delante. `mc-server`
    // es quien tiene el mundo, el difusor y los registros; `mc-bedrock` solo traduce.
    let session_data_root = data_root.clone();
    let factory: mc_bedrock::BedrockSessionFactory = std::sync::Arc::new(move |bridge, _peer| {
        let mut session = Session::new(
            bridge,
            status,
            encoder,
            profiles,
            catalog,
            game_version,
            dimensions.world(Dimension::Overworld),
            dimensions.broadcaster(Dimension::Overworld),
            players,
            positions,
            session_data_root.clone(),
            seed,
        )
        .with_hub(hub)
        .with_dimensions(dimensions)
        .with_world_rules(rules)
        .with_events(plugins);
        if let Some(drops) = block_drops {
            session = session.with_block_drops(drops);
        }
        session = session.with_gameplay(gameplay);
        if let Err(error) = session.run() {
            server_log::warn(&format!("sesión Bedrock terminada: {error:?}"));
        }
    });
    let stopping = || shutdown::requested() || hub.stop_requested();
    let nethernet = nethernet_config.map(|(address, config)| {
        NetherNetGateway::new(address, config, std::sync::Arc::clone(&factory))
    });
    thread::scope(|scope| {
        if let Some(mut gateway) = bedrock {
            scope.spawn(move || {
                if let Err(error) = gateway.run(stopping) {
                    server_log::error(&format!("la puerta Bedrock se cerró: {error}"));
                }
            });
        }
        if let Some(nethernet) = nethernet {
            scope.spawn(move || nethernet.run(stopping, server_log::info));
        }
        let world_path = &world_path;
        let rules_path = &rules_path;
        let stopping = &stopping;
        scope.spawn(move || {
            // Reloj por fecha límite: el trabajo del tic no se suma a la espera, así que el
            // mundo va a 20 tics por segundo de verdad (antes 50 ms + lo que tardara el tic).
            let mut next_tick = Instant::now() + TICK_INTERVAL;
            while !stopping() {
                for error in plugins.drain() {
                    server_log::warn(&format!("plugin: {error}"));
                }
                let now = Instant::now();
                if next_tick > now {
                    thread::sleep(next_tick - now);
                    next_tick += TICK_INTERVAL;
                } else if now - next_tick > TICK_INTERVAL * 20 {
                    // Más de un segundo atrás (pausa del sistema): se sigue desde ahora en
                    // vez de encadenar cientos de tics seguidos.
                    next_tick = now + TICK_INTERVAL;
                } else {
                    next_tick += TICK_INTERVAL;
                }
                // Cada dimensión simula su mundo y avisa solo a los suyos. La hora y el
                // clima solo avanzan en el overworld: el Nether y el End tienen la hora
                // fija y no llueve.
                let snapshot = players.snapshot();
                for (dimension, world, chat) in dimensions.each() {
                    // Solo avanza lo que está a la distancia de simulación de algún jugador
                    // de esta dimensión.
                    let around: Vec<(f64, f64)> = snapshot
                        .iter()
                        .filter(|player| dimensions.player_dimension(player.entity_id) == dimension)
                        .map(|player| (player.x, player.z))
                        .collect();
                    let events = {
                        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
                        guard.set_simulation_area(&around, rules.simulation_distance);
                        guard.step_drops(Instant::now())
                    };
                    world_tick::publish_drop_events(chat, encoder, &events);
                    world_tick::step_primed_for(
                        world,
                        players,
                        &|entity_id| dimensions.player_dimension(entity_id) == dimension,
                        chat,
                        encoder,
                        block_drops,
                    );
                    world_tick::tick_falling(world, players, chat, encoder);
                    world_tick::tick_fluids(world, chat, encoder);
                    world_tick::tick_neighbor_updates_with_drops(world, players, chat, encoder, block_drops);
                    block_tick::tick_blocks_for(
                        world,
                        players,
                        &|entity_id| dimensions.player_dimension(entity_id) == dimension,
                        chat,
                        encoder,
                        block_drops,
                    );
                    // Criaturas, proyectiles, orbes y explosiones de creeper (con su botín).
                    mc_network::application::combat_tick::tick_for(
                        world,
                        players,
                        &|entity_id| dimensions.player_dimension(entity_id) == dimension,
                        chat,
                        encoder,
                        mc_network::application::combat_tick::Loot {
                            blocks: block_drops,
                            entities: entity_drops,
                        },
                    );
                    if dimension == Dimension::Overworld {
                        world_tick::tick_clock(world, chat, encoder);
                        world_tick::tick_weather(world, chat, encoder);
                    }
                    // Hornos, tolvas, cofres y dispensadores de esta dimensión. El reloj
                    // y el clima siguen siendo solo del overworld.
                    block_entity_tick::tick(world, dimension, gameplay, players, chat, encoder);
                }
            }
        });
        scope.spawn(move || {
            let mut last_save = Instant::now();
            while !stopping() {
                thread::sleep(SAVE_POLL);
                let request = hub.take_save_request();
                if request == SAVE_NONE && last_save.elapsed() < SAVE_INTERVAL {
                    continue;
                }
                last_save = Instant::now();
                // Memoria: el terreno que nadie puede ver se libera (lo que cambió se
                // guarda antes en su región; el resto se regenera igual).
                let snapshot = players.snapshot();
                for (dimension, world, _) in dimensions.each() {
                    let positions: Vec<(f64, f64)> = snapshot
                        .iter()
                        .filter(|player| dimensions.player_dimension(player.entity_id) == dimension)
                        .map(|player| (player.x, player.z))
                        .collect();
                    world
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .evict_far_terrain(&positions, TERRAIN_KEEP_RADIUS, TERRAIN_MIN_AGE, TERRAIN_MAX_CHUNKS);
                }
                // `/save-off` para el guardado automático; `/save-all` guarda igual.
                if hub.saving_disabled() && request == SAVE_NONE {
                    continue;
                }
                save_world(dimensions, world_path, rules_path, level_base, gameplay, request == SAVE_NONE);
                gameplay.save_block_entities();
            }
        });
        scope.spawn(move || {
            while !stopping() {
                let line = match console_rx.recv_timeout(SAVE_POLL) {
                    Ok(line) => line,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                if line.trim().is_empty() {
                    continue;
                }
                server_log::write("INFO", &format!("> {line}"));
                let mut console = ConsoleHost::new(SourceKind::Console, hub, world, players, chat, encoder, catalog)
                    .with_world_broadcaster(dimensions.broadcaster(Dimension::Overworld))
                    .with_extra_worlds([
                        dimensions.world(Dimension::Nether),
                        dimensions.world(Dimension::End),
                    ]);
                for output in console.run(&line) {
                    server_log::info(&output);
                }
            }
        });
        if properties.enable_rcon {
            if properties.rcon_password.is_empty() {
                server_log::warn("enable-rcon=true sin rcon.password: RCON no arranca");
            } else {
                match TcpListener::bind((host.as_str(), properties.rcon_port)) {
                    Ok(listener) => {
                        server_log::info(&format!("RCON en {host}:{}", properties.rcon_port));
                        let password = properties.rcon_password.clone();
                        scope.spawn(move || {
                            let execute = |line: &str| {
                                server_log::write("INFO", &format!("[rcon] > {line}"));
                                let mut console =
                                    ConsoleHost::new(SourceKind::Rcon, hub, world, players, chat, encoder, catalog)
                                        .with_world_broadcaster(dimensions.broadcaster(Dimension::Overworld))
                                        .with_extra_worlds([
                                            dimensions.world(Dimension::Nether),
                                            dimensions.world(Dimension::End),
                                        ]);
                                console.run(line).join("\n")
                            };
                            if let Err(error) = rcon::serve(listener, &password, &execute, stopping) {
                                server_log::error(&format!("RCON se detuvo: {error}"));
                            }
                        });
                    }
                    Err(error) => server_log::error(&format!("no se pudo abrir RCON: {error}")),
                }
            }
        }
        if properties.enable_query {
            match UdpSocket::bind((host.as_str(), properties.query_port)) {
                Ok(socket) => {
                    server_log::info(&format!("Query en {host}:{}", properties.query_port));
                    let motd = properties.motd.clone();
                    let port = properties.server_port;
                    let ip = host.clone();
                    let version = game_version.name.to_owned();
                    let max_players = properties.max_players;
                    scope.spawn(move || {
                        let info = || query::QueryInfo {
                            motd: motd.clone(),
                            version: version.clone(),
                            map: "world".to_owned(),
                            players: players.snapshot().into_iter().map(|player| player.name).collect(),
                            max_players,
                            port,
                            ip: ip.clone(),
                        };
                        if let Err(error) = query::serve(socket, &info, stopping) {
                            server_log::error(&format!("Query se detuvo: {error}"));
                        }
                    });
                }
                Err(error) => server_log::error(&format!("no se pudo abrir Query: {error}")),
            }
        }

        // El bucle de aceptación no bloquea para poder mirar la señal de cierre.
        if let Err(error) = listener.set_nonblocking(true) {
            server_log::error(&format!("no se pudo poner el listener en modo no bloqueante: {error}"));
        }
        while !stopping() {
            match listener.accept() {
                Ok((stream, _)) => {
                    if let Err(error) = stream.set_nonblocking(false) {
                        server_log::error(&format!("no se pudo preparar la conexión: {error}"));
                        continue;
                    }
                    let data_root = &data_root;
                    scope.spawn(move || {
                        let peer = stream.peer_addr().ok();
                        let transport = match TcpTransport::new(stream)
                            .map(|tcp| TranslatingTransport::new(tcp, java_compatibility))
                        {
                            Ok(transport) => transport,
                            Err(error) => {
                                server_log::error(&format!("conexión {peer:?} no se pudo configurar: {error}"));
                                return;
                            }
                        };
                        let mut session = Session::new(
                            transport,
                            status,
                            encoder,
                            profiles,
                            catalog,
                            game_version,
                            dimensions.world(Dimension::Overworld),
                            dimensions.broadcaster(Dimension::Overworld),
                            players,
                            positions,
                            data_root.clone(),
                            seed,
                        )
                        .with_hub(hub)
                        .with_dimensions(dimensions)
                        .with_world_rules(rules)
                        .with_events(plugins);
                        if let Some(drops) = block_drops {
                            session = session.with_block_drops(drops);
                        }
                        session = session.with_gameplay(gameplay);
                        if let Err(error) = session.run() {
                            server_log::warn(&format!("conexión {peer:?} terminada: {error:?}"));
                        }
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(ACCEPT_POLL_INTERVAL);
                }
                Err(error) => {
                    server_log::error(&format!("no se pudo aceptar una conexión: {error}"));
                    thread::sleep(ACCEPT_POLL_INTERVAL);
                }
            }
        }

        // Cierre que no corta un guardado: se echa a todos (cada sesión guarda a su
        // jugador al salir) y se espera a que se vayan antes de escribir el mundo.
        server_log::info("cerrando el servidor");
        hub.request_stop();
        let reason = Text::key("multiplayer.disconnect.server_shutdown");
        for player in hub.players() {
            hub.order(player.entity_id, PlayerOrder::Kick(reason.clone()));
        }
        let started = Instant::now();
        while players.count() > 0 && started.elapsed() < SHUTDOWN_GRACE {
            thread::sleep(ACCEPT_POLL_INTERVAL);
        }
        gameplay.save_block_entities();
    });

    // Salida limpia: el mundo queda escrito antes de terminar (también con `/save-off`).
    for (dimension, world, _) in dimensions.each() {
        if let Err(error) = world.lock().unwrap_or_else(PoisonError::into_inner).save_unsaved_chunks() {
            server_log::error(&format!("no se pudieron guardar los chunks de {} al salir: {error}", dimension.key()));
        }
    }
    save_world(dimensions, &world_path, &rules_path, level_base, gameplay, false);
    server_log::info("guardado; saliendo");
    Ok(())
}

fn mode_line(properties: &server_properties::ServerProperties, brand: &str) -> String {
    let mut on = Vec::new();
    if properties.vanilla {
        on.push("vanilla");
    }
    if properties.paper {
        on.push("paper");
    }
    if properties.fabric {
        on.push("fabric");
    }
    if on.is_empty() {
        format!("sin modo de jar · marca \"{brand}\"")
    } else {
        format!("{} · marca \"{brand}\"", on.join(" · "))
    }
}
