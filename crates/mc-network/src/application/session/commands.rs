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
    fn select_block(&mut self, block: &block_palette::PaletteBlock) -> Result<(), SessionError> {
        if let Some(index) = self.inventory.hotbar_index_of(block.item_id) {
            self.inventory.set_selected(index);
            self.send(&ClientboundPacket::SetHeldSlot { slot: index as i32 })?;
        } else {
            let stack = ItemStack::of(block.item_id);
            let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
            self.inventory.set_slot(menu_slot, stack);
            let state_id = self.next_inventory_state();
            self.send(&ClientboundPacket::SetContainerSlot {
                state_id,
                slot: menu_slot as i16,
                item: stack,
            })?;
        }
        self.sync_equipment()?;
        self.message_local(&format!("Ahora colocas: {}", block.name))
    }

    fn send_abilities(&mut self) -> Result<(), SessionError> {
        self.send(&ClientboundPacket::Abilities {
            invulnerable: self.creative,
            flying: self.flying,
            can_fly: self.creative,
            instabuild: self.creative,
        })
    }

    fn run_command(&mut self, line: &str) -> Result<(), SessionError> {
        match command::parse(line) {
            Command::Help => self.message_local(command::help_text()),
            Command::Spawn => self.teleport(0.5, f64::from(terrain::spawn_height()), 0.5),
            Command::Teleport { x, y, z } => self.teleport(x, y, z),
            Command::GameMode { creative } => {
                self.creative = creative;
                self.flying = false;
                self.fall_distance = 0.0;
                if creative {
                    self.dead = false;
                    self.vitals = Vitals::FULL;
                }
                self.send(&ClientboundPacket::GameEvent {
                    event: 3,
                    param: if creative { 1.0 } else { 0.0 },
                })?;
                self.send_abilities()?;
                self.send_health()?;
                self.message_local(if creative {
                    "Modo creativo"
                } else {
                    "Modo supervivencia"
                })
            }
            Command::List => {
                let names: Vec<String> = self
                    .entities
                    .snapshot()
                    .into_iter()
                    .map(|player| player.name)
                    .collect();
                self.message_local(&format!(
                    "Jugadores ({}): {}",
                    names.len(),
                    names.join(", ")
                ))
            }
            Command::Say { message } => {
                let text = format!("[{}] {}", self.player_name, message);
                self.broadcast_system(text)
            }
            Command::Me { action } => {
                let text = format!("* {} {}", self.player_name, action);
                self.broadcast_system(text)
            }
            Command::Weather { rain, thunder } => {
                let weather = if thunder { 2 } else if rain { 1 } else { 0 };
                self.world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_weather(weather);
                for packet in world_tick::weather_packets(weather) {
                    self.broadcast_packet(&packet)?;
                }
                self.broadcast_system(format!(
                    "Clima: {}",
                    if thunder {
                        "tormenta"
                    } else if rain {
                        "lluvia"
                    } else {
                        "despejado"
                    }
                ))
            }
            Command::Difficulty { level } => {
                self.world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_difficulty(level);
                self.send(&ClientboundPacket::ChangeDifficulty {
                    level,
                    locked: false,
                })?;
                self.message_local(&format!("Dificultad: {}", difficulty_name(level)))
            }
            Command::Time { ticks } => {
                self.world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_time(ticks);
                self.broadcast_packet(&ClientboundPacket::SetTime { total_ticks: ticks })?;
                self.message_local(&format!("Hora fijada en {ticks} ticks"))
            }
            Command::Block { name } => match block_palette::by_name(&name) {
                Some(block) => self.select_block(block),
                None => {
                    let options = block_palette::names().join(", ");
                    self.message_local(&format!("Bloque desconocido. Opciones: {options}"))
                }
            },
            Command::Unknown => self.message_local("Comando desconocido. Usa /help"),
        }
    }
}
