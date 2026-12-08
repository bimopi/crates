impl<'a, T, P, E, R, B, D, S> Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{

    fn apply_order_now(&mut self, order: PlayerOrder) -> Result<(), SessionError> {
        match order {
            PlayerOrder::Kick(reason) => {
                // Se manda y se marca; el bucle cierra la conexión en la siguiente vuelta.
                println!("[jugador] {} expulsado: {}", self.player_name, reason.plain());
                self.send_server(ServerPacket::Disconnect { reason: reason.clone() })?;
                self.server.kicked = Some(reason);
                Ok(())
            }
            PlayerOrder::SetGameMode(mode) => self.set_game_mode(mode),
            PlayerOrder::Teleport { x, y, z, yaw, pitch } => self.teleport_to(x, y, z, yaw, pitch),
            PlayerOrder::Give { item_id, count } => {
                for stack in vanilla_commands::stacks_for(item_id, count) {
                    if !self.give_item(stack)? {
                        // Sin sitio: cae a los pies, como `ItemEntity` de `/give`.
                        if let Some(position) = self.feet_block() {
                            self.spawn_drop(position, stack)?;
                        }
                    }
                }
                Ok(())
            }
            PlayerOrder::Clear { item, max, reply } => {
                let removed = self.clear_items(item, max)?;
                let _ = reply.try_send(removed);
                Ok(())
            }
            PlayerOrder::Kill => {
                let name = self.player_name.clone();
                self.die_with(format!("{name} fue eliminado"))
            }
            PlayerOrder::RefreshPermissions => self.send_permissions(),
            PlayerOrder::Message(text) => self.system_text(text),
            PlayerOrder::EffectGive { effect, ticks, amplifier, particles } => {
                let mut instance = crate::domain::effects::EffectInstance::new(
                    crate::domain::effects::Effect(effect),
                    ticks,
                    amplifier,
                );
                instance.visible = particles;
                self.give_effect(instance)
            }
            PlayerOrder::EffectClear { effect } => self.clear_effects(effect),
            PlayerOrder::Experience { amount, levels, set } => self.command_experience(amount, levels, set),
            PlayerOrder::Enchant { enchantment, level } => self.enchant_held(&enchantment, level),
        }
    }

    /// `/effect clear`: quita uno o todos los efectos y se lo dice al cliente.
    fn clear_effects(&mut self, effect: Option<i32>) -> Result<(), SessionError> {
        let removed: Vec<crate::domain::effects::Effect> = match effect {
            Some(id) => {
                let effect = crate::domain::effects::Effect(id);
                if self.combat.effects.remove(effect) {
                    vec![effect]
                } else {
                    Vec::new()
                }
            }
            None => self.combat.effects.clear(),
        };
        for effect in removed {
            self.send(&ClientboundPacket::Combat(crate::domain::combat::packets::CombatPacket::RemoveEffect {
                entity_id: self.entity_id,
                effect: effect.0,
            }))?;
        }
        Ok(())
    }

    /// `/xp add|set` (`ExperienceCommand`): puntos o niveles. Fijar puntos por encima
    /// de lo que cabe en el nivel no hace nada, como vanilla.
    fn command_experience(&mut self, amount: i32, levels: bool, set: bool) -> Result<(), SessionError> {
        let experience = &mut self.phase6.extras.experience;
        match (levels, set) {
            (true, false) => experience.add_levels(amount),
            (false, false) => experience.add_points(amount),
            (true, true) => {
                let current = experience.level;
                experience.add_levels(amount - current);
            }
            (false, true) => {
                let needed = crate::domain::experience::needed_for_next(experience.level);
                if amount > needed {
                    return Ok(());
                }
                experience.progress = amount as f32 / needed as f32;
            }
        }
        self.phase6.dirty = true;
        self.send_experience()
    }

    /// `/enchant` sobre la pila de la mano: tiene que admitir el encantamiento y no
    /// chocar con los que ya lleva (`EnchantCommand`). Si no, se le avisa al jugador.
    fn enchant_held(&mut self, enchantment: &str, level: i32) -> Result<(), SessionError> {
        let held = self.inventory.held();
        let name = McText::literal(self.player_name.clone());
        if held.is_empty() {
            return self.system_text(McText::translatable("commands.enchant.failed.itemless", vec![name]).color("red"));
        }
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let registry = &gameplay.enchantments;
        let Some(def) = registry.get(enchantment) else {
            return Ok(());
        };
        let current = held.enchantments();
        let clashes = current
            .0
            .iter()
            .any(|(other, _)| *other != def.name && !registry.compatible(other, &def.name));
        if !def.can_enchant(held) || clashes {
            return self.system_text(McText::translatable("commands.enchant.failed.incompatible", vec![name]).color("red"));
        }
        let mut enchantments = current;
        // `ItemEnchantments.Mutable.upgrade`: se queda el nivel más alto.
        let level = level.max(enchantments.level(&def.name));
        enchantments.set(&def.name, level);
        let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
        self.inventory.set_slot(menu_slot, held.with_enchantments(enchantments));
        self.resync_held()
    }

    /// Cambia el modo de juego (`ServerPlayer.setGameMode`): habilidades, salud, la
    /// lista de jugadores de todos y el modo guardado.
    fn set_game_mode(&mut self, mode: u8) -> Result<(), SessionError> {
        let mode = mode.min(3);
        self.server.game_mode = mode;
        self.creative = mode == 1;
        self.flying = mode == 3;
        self.fall_distance = 0.0;
        if mode == 1 || mode == 3 {
            self.dead = false;
            self.vitals = Vitals::FULL;
            self.breath = Breath::FRESH;
        }
        self.send(&ClientboundPacket::GameEvent {
            event: GAME_EVENT_CHANGE_GAME_MODE,
            param: f32::from(mode),
        })?;
        self.send_abilities()?;
        self.send_health()?;
        self.server_hub().update_player(self.entity_id, |info| info.game_mode = mode);
        self.broadcast_packet_everywhere(&ClientboundPacket::Server(ServerPacket::PlayerInfoUpdate {
            actions: info_actions::UPDATE_GAME_MODE,
            entries: vec![self.info_update()],
        }))
    }

    /// Habilidades del modo actual (`GameType.updatePlayerAbilities`).
    fn send_abilities(&mut self) -> Result<(), SessionError> {
        let mode = self.server.game_mode;
        let creative = mode == 1;
        let spectator = mode == 3;
        self.send(&ClientboundPacket::Abilities {
            invulnerable: creative || spectator,
            flying: self.flying || spectator,
            can_fly: creative || spectator,
            instabuild: creative,
        })
    }

    /// Teletransporte de comando: posición y rotación, sin mensaje propio (lo pone el comando).
    fn teleport_to(&mut self, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) -> Result<(), SessionError> {
        self.fall_distance = 0.0;
        self.server.movement.reset();
        self.ensure_chunks(x, z)?;
        self.send_position(x, y, z, yaw, pitch)?;
        self.remember_motion(Some((x, y, z)), Some((yaw, pitch)), self.sent_on_ground);
        Ok(())
    }

    /// Quita objetos del inventario (`/clear`): todos, o los de `item`, hasta `max`.
    /// Con `max = 0` solo cuenta. Devuelve cuántos.
    fn clear_items(&mut self, item: Option<i32>, max: Option<i32>) -> Result<i32, SessionError> {
        let limit = max.unwrap_or(i32::MAX);
        let mut total = 0;
        let mut changed = false;
        for slot in inventory::ARMOR_MENU_START..inventory::MENU_SLOTS {
            let stack = self.inventory.slot(slot);
            if stack.is_empty() || item.is_some_and(|wanted| wanted != stack.item_id) {
                continue;
            }
            if limit == 0 {
                total += stack.count;
                continue;
            }
            let take = stack.count.min(limit - total);
            if take <= 0 {
                break;
            }
            total += take;
            let left = stack.count - take;
            let rest = if left > 0 {
                ItemStack { count: left, ..stack }
            } else {
                ItemStack::empty()
            };
            self.inventory.set_slot(slot, rest);
            changed = true;
        }
        if changed {
            self.send_inventory()?;
            self.sync_equipment()?;
        }
        Ok(total)
    }

    // ------------------------------------------------------------ lista y latencia

    /// El keepalive volvió: latencia nueva, anunciada a todos como en vanilla.
    fn note_keep_alive_reply(&mut self, round_trip: Duration) -> Result<(), SessionError> {
        self.server.note_latency(round_trip);
        let latency = self.server.latency;
        self.server_hub().update_player(self.entity_id, |info| info.latency = latency);
        if !self.joined {
            return Ok(());
        }
        self.broadcast_packet_everywhere(&ClientboundPacket::Server(ServerPacket::PlayerInfoUpdate {
            actions: info_actions::UPDATE_LATENCY,
            entries: vec![self.info_update()],
        }))
    }

    // ------------------------------------------------------------ construir y anti-trampas

    /// ¿Puede este jugador cambiar bloques en `position`? Aventura y espectador no
    /// (`mayBuild`), y quien no es operador no toca la zona protegida del origen
    /// (`MinecraftServer.isUnderSpawnProtection`).
    fn may_edit(&self, position: BlockCoord) -> bool {
        if self.server.game_mode >= 2 {
            return false;
        }
        let radius = self.server_hub().config.spawn_protection;
        if radius <= 0 || self.permission() > 0 || self.server_hub().access().ops.is_empty() {
            return true;
        }
        position.x.abs().max(position.z.abs()) > radius
    }

    /// Alcance de rotura y colocación desde los ojos.
    fn within_reach(&self, position: BlockCoord) -> bool {
        let Some(feet) = self.feet() else {
            return true;
        };
        let reachable = multiplayer::within_block_reach(feet, position, self.creative);
        if !reachable {
            println!(
                "[anti-trampas] {} intentó tocar {},{},{} fuera de su alcance",
                self.player_name, position.x, position.y, position.z
            );
        }
        reachable
    }

    /// `moved too quickly`: falso si el salto es demasiado grande para un paquete.
    fn passes_speed_check(&mut self, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
        let enabled = self.server_hub().config.movement_check
            && self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .game_rules()
                .bool("player_movement_check");
        if !enabled || self.server.game_mode == 3 {
            return true;
        }
        let limit = if self.combat.fall_flying {
            crate::application::multiplayer::MAX_ELYTRA_MOVED_SQUARED
        } else {
            crate::application::multiplayer::MAX_MOVED_SQUARED
        };
        let accepted = self.server.movement.accept_within(from, to, Instant::now(), limit);
        if !accepted {
            println!(
                "[anti-trampas] {} se movió demasiado rápido: {:.2},{:.2},{:.2}",
                self.player_name,
                to.0 - from.0,
                to.1 - from.1,
                to.2 - from.2
            );
        }
        accepted
    }

    /// Lote de chunks permitido ahora por el ritmo del cliente.
    fn chunk_allowance(&mut self) -> usize {
        self.server.pacer.allowance(Instant::now())
    }

    fn chunk_batch_sent(&mut self, count: usize) {
        self.server.pacer.sent(count, Instant::now());
    }

    // ------------------------------------------------------------ comandos propios

    fn select_block(&mut self, block: &block_palette::PaletteBlock) -> Result<(), SessionError> {
        self.hold_item(block.item_id)?;
        self.message_local(&format!("Ahora colocas: {}", block.name))
    }

    /// Pone `item_id` en la mano: lo selecciona si ya está en la barra, o lo mete en la
    /// casilla seleccionada.
    fn hold_item(&mut self, item_id: i32) -> Result<(), SessionError> {
        if let Some(index) = self.inventory.hotbar_index_of(item_id) {
            self.inventory.set_selected(index);
            self.send(&ClientboundPacket::SetHeldSlot { slot: index as i32 })?;
        } else {
            let stack = ItemStack::of(item_id);
            let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
            self.inventory.set_slot(menu_slot, stack);
            let state_id = self.next_inventory_state();
            self.send(&ClientboundPacket::SetContainerSlot {
                state_id,
                slot: menu_slot as i16,
                item: stack,
            })?;
        }
        self.sync_equipment()
    }

    /// `/mobs`: resumen de criaturas, o `/mobs clear` para quitarlas todas.
    fn run_mobs(&mut self, clear: bool) -> Result<(), SessionError> {
        if clear {
            let ids = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear_mobs();
            let count = ids.len();
            if !ids.is_empty() {
                self.broadcast_packet(&ClientboundPacket::RemoveEntities { ids })?;
            }
            return self.message_local(&format!("Criaturas quitadas: {count}"));
        }
        let stats = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mob_stats();
        let busiest = match stats.busiest_chunk {
            Some(((x, z), count)) => format!("chunk {x},{z} con {count}"),
            None => "ninguno".to_owned(),
        };
        self.message_local(&format!(
            "Criaturas: {} ({} de huevo). Chunk con más: {busiest}. Último tic: {} µs.",
            stats.total, stats.persistent, stats.tick_micros
        ))
    }

    fn run_legacy(&mut self, command: vanilla_commands::LegacyCommand) -> Result<(), SessionError> {
        match command {
            vanilla_commands::LegacyCommand::Spawn => {
                let (x, y, z) = self.player_spawn()?;
                self.teleport(x, y, z)
            }
            vanilla_commands::LegacyCommand::Block(name) => match block_palette::by_name(&name) {
                Some(block) => self.select_block(block),
                None => {
                    let options = block_palette::names().join(", ");
                    self.message_local(&format!("Bloque desconocido. Opciones: {options}"))
                }
            },
            vanilla_commands::LegacyCommand::Egg(kind) => match MobKind::from_name(&kind) {
                Some(kind) => {
                    self.hold_item(kind.spawn_egg())?;
                    self.message_local(&format!("Ahora tienes un huevo de {}", kind.name()))
                }
                None => self.message_local("Huevos: cow, pig, sheep, chicken"),
            },
            vanilla_commands::LegacyCommand::Mobs { clear } => self.run_mobs(clear),
        }
    }
}

impl<'a, T, P, E, R, B, D, S> McCommandSource for Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{
    fn permission_level(&self) -> u8 {
        self.server.source.level
    }

    fn player_names(&self) -> Vec<String> {
        self.entities.snapshot().into_iter().map(|player| player.name).collect()
    }
}

impl<'a, T, P, E, R, B, D, S> CommandHost for Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{
    fn source(&self) -> &SourceInfo {
        &self.server.source
    }

    fn hub(&self) -> &ServerHub {
        self.server_hub()
    }

    fn world(&self) -> &Mutex<WorldState> {
        self.world
    }

    fn all_worlds(&self) -> Vec<&Mutex<WorldState>> {
        match self.dimensions {
            Some(dimensions) => dimensions.each().map(|(_, world, _)| world).collect(),
            None => vec![self.world],
        }
    }

    fn overworld(&self) -> &Mutex<WorldState> {
        match self.dimensions {
            Some(dimensions) => dimensions.world(Dimension::Overworld),
            None => self.world,
        }
    }

    fn online(&self) -> Vec<PlayerSnapshot> {
        self.entities.snapshot()
    }

    fn feedback(&mut self, text: McText) {
        let _ = self.system_text(text);
    }

    fn broadcast(&mut self, packet: &ClientboundPacket) {
        // Lo del mundo, a la dimensión de este jugador; el resto, a todos.
        let _ = if crate::application::commands::world_scoped(packet) {
            self.broadcast_packet(packet)
        } else {
            self.broadcast_packet_everywhere(packet)
        };
    }

    fn send_to(&mut self, entity_id: i32, packet: &ClientboundPacket) {
        if entity_id == self.entity_id {
            let _ = self.send(packet);
            return;
        }
        let Some(target) = self.server_hub().player(entity_id) else {
            return;
        };
        if let Ok(payload) = packet::encode_clientbound(packet, self.encoder) {
            self.send_to_subscription(target.subscription, frame::encode(&payload));
        }
    }

    fn apply_order(&mut self, order: PlayerOrder) {
        let _ = self.apply_order_now(order);
    }

    fn chat_type(&self, name: &str) -> i32 {
        self.registry_index("minecraft:chat_type", name).unwrap_or(0)
    }

    fn allocate_entity_id(&self) -> i32 {
        self.entities.allocate_entity_id()
    }

    fn legacy(&mut self, command: vanilla_commands::LegacyCommand) -> mc_commands::domain::error::CommandResult {
        match self.run_legacy(command) {
            Ok(()) => Ok(1),
            Err(_) => Ok(0),
        }
    }
}

/// Puntos dentro del nivel actual, como `/xp query points` (`experienceProgress ·
/// getXpNeededForNextLevel`, redondeado).
fn experience_points(experience: &crate::domain::experience::Experience) -> i32 {
    (experience.progress * crate::domain::experience::needed_for_next(experience.level) as f32).round() as i32
}
