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

    fn stop_using(&mut self) -> Result<(), SessionError> {
        if let Some(using) = self.combat.using.take() {
            self.broadcast_living_flags(false, using.hand)?;
        }
        Ok(())
    }

    /// Soltar el clic derecho: dispara el arco cargado o baja el escudo.
    fn release_combat_item(&mut self) -> Result<(), SessionError> {
        let Some(using) = self.combat.using else {
            return Ok(());
        };
        self.stop_using()?;
        if using.kind == UseKind::Bow {
            let charge = using.started.elapsed().as_secs_f32() * 20.0;
            self.shoot_bow(using.menu_slot, charge)?;
        }
        Ok(())
    }

    /// Termina de beber y cancela lo que ya no está en la mano.
    fn tick_item_use(&mut self) -> Result<(), SessionError> {
        let Some(using) = self.combat.using else {
            return Ok(());
        };
        if self.inventory.slot(using.menu_slot).item_id != using.item_id || self.inventory.slot(using.menu_slot).is_empty() {
            return self.stop_using();
        }
        if using.kind == UseKind::Drink
            && using.started.elapsed() >= Duration::from_millis(u64::from(effects::DRINK_TICKS) * 50)
        {
            self.stop_using()?;
            self.finish_drinking(using.menu_slot)?;
        }
        Ok(())
    }

    /// `PotionItem.finishUsingItem` y la leche: efectos o limpiarlos, y el envase vacío.
    fn finish_drinking(&mut self, menu_slot: usize) -> Result<(), SessionError> {
        let stack = self.inventory.slot(menu_slot);
        let name = item_name(stack.item_id);
        let empty = if name == "milk_bucket" {
            for effect in self.combat.effects.clear() {
                self.send(&ClientboundPacket::Combat(CombatPacket::RemoveEffect {
                    entity_id: self.entity_id,
                    effect: effect.0,
                }))?;
            }
            if self.combat.absorption > 0.0 {
                self.combat.absorption = 0.0;
                self.send_absorption()?;
            }
            "bucket"
        } else {
            if let Some(potion) = stack.potion() {
                for effect in effects::potion_effects(potion) {
                    self.give_effect(effect)?;
                }
            }
            "glass_bottle"
        };
        self.sound_here("minecraft:entity.generic.drink", SoundSource::Players, 1.0)?;
        if self.creative {
            return Ok(());
        }
        let container = ItemStack::one(item_id_of(empty));
        if stack.count <= 1 {
            self.inventory.set_slot(menu_slot, container);
            let state_id = self.next_inventory_state();
            self.send(&ClientboundPacket::SetContainerSlot {
                state_id,
                slot: menu_slot as i16,
                item: container,
            })?;
            self.sync_equipment()
        } else {
            self.consume_slot(menu_slot)?;
            if !self.give_item(container)? {
                if let Some(position) = self.feet_block() {
                    self.spawn_drop(position, container)?;
                }
            }
            Ok(())
        }
    }

    /// Casilla con flechas: primero las manos, luego el inventario (`Player.getProjectile`).
    fn find_arrows(&self) -> Option<usize> {
        let arrow = item_id_of("arrow");
        let order = std::iter::once(inventory::OFFHAND_MENU_SLOT)
            .chain(std::iter::once(inventory::HOTBAR_MENU_START + self.inventory.selected()))
            .chain(inventory::HOTBAR_MENU_START..inventory::HOTBAR_MENU_START + inventory::HOTBAR_SIZE)
            .chain(inventory::MAIN_MENU_START..inventory::HOTBAR_MENU_START);
        order
            .into_iter()
            .find(|slot| {
                let stack = self.inventory.slot(*slot);
                !stack.is_empty() && stack.item_id == arrow
            })
    }

    /// `BowItem.releaseUsing`: la flecha sale con la fuerza de la carga.
    fn shoot_bow(&mut self, bow_slot: usize, charge_ticks: f32) -> Result<(), SessionError> {
        let power = projectiles::bow_power(charge_ticks);
        if power < 0.1 {
            return Ok(());
        }
        let arrows = self.find_arrows();
        if arrows.is_none() && !self.creative {
            return Ok(());
        }
        let Some(feet) = self.feet() else {
            return Ok(());
        };
        let from = (feet.0, feet.1 + EYE_HEIGHT - 0.1, feet.2);
        let base = projectiles::launch_velocity(self.sent_yaw, self.sent_pitch, 1.0);
        let gaussians = self.gaussians();
        let velocity = projectiles::aimed_velocity(base, f64::from(power) * 3.0, 1.0, gaussians);
        let bow = self.inventory.slot(bow_slot);
        let entity_id = self.entities.allocate_entity_id();
        let mut arrow = Projectile::new(entity_id, ProjectileKind::Arrow, Shooter::Player(self.entity_id), from, velocity);
        let saves_arrow = enchantments::infinity_saves_arrow(bow.enchantment_level("infinity"));
        arrow.critical = power >= 1.0;
        // `BowItem.releaseUsing`: una flecha disparada con Infinidad no se puede recoger.
        arrow.pickup = !self.creative && !saves_arrow;
        arrow.enchant_damage = enchantments::power_bonus(bow.enchantment_level("power"));
        arrow.punch = bow.enchantment_level("punch");
        arrow.ignite_ticks = enchantments::flame_ticks(bow.enchantment_level("flame"));
        self.launch(arrow)?;
        if !self.creative {
            if let Some(slot) = arrows {
                // `find_arrows` solo ve `minecraft:arrow`. Infinidad no gasta esa flecha.
                if !saves_arrow {
                    self.consume_slot(slot)?;
                }
            }
            let event = if bow_slot == inventory::OFFHAND_MENU_SLOT {
                combat_packets::EVENT_OFFHAND_BREAK
            } else {
                combat_packets::EVENT_MAINHAND_BREAK
            };
            self.wear_slot(bow_slot, 1, event)?;
        }
        self.sound_here(ProjectileKind::Arrow.throw_sound(), SoundSource::Players, 1.0 / 1.2 + power * 0.5)
    }

    /// Lanzar una bola de nieve, un huevo o una perla (`ThrowableItem`).
    fn throw(&mut self, kind: ProjectileKind, menu_slot: usize, yaw: f32, pitch: f32) -> Result<(), SessionError> {
        if kind == ProjectileKind::EnderPearl
            && self.combat.pearl_ready_at.is_some_and(|ready| Instant::now() < ready)
        {
            return Ok(());
        }
        let Some(feet) = self.feet() else {
            return Ok(());
        };
        let from = (feet.0, feet.1 + EYE_HEIGHT - 0.1, feet.2);
        let base = projectiles::launch_velocity(yaw, pitch, 1.0);
        let gaussians = self.gaussians();
        let velocity = projectiles::aimed_velocity(base, projectiles::THROW_POWER, 1.0, gaussians);
        let entity_id = self.entities.allocate_entity_id();
        let projectile = Projectile::new(entity_id, kind, Shooter::Player(self.entity_id), from, velocity);
        self.launch(projectile)?;
        self.sound_here(kind.throw_sound(), SoundSource::Neutral, 0.4)?;
        if kind == ProjectileKind::EnderPearl {
            self.combat.pearl_ready_at = Some(Instant::now() + Duration::from_secs(1));
            self.send(&ClientboundPacket::Combat(CombatPacket::Cooldown {
                group: "minecraft:ender_pearl",
                ticks: 20,
            }))?;
        }
        if !self.creative {
            self.consume_slot(menu_slot)?;
        }
        Ok(())
    }

    fn launch(&mut self, projectile: Projectile) -> Result<(), SessionError> {
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .spawn_projectile(projectile);
        let (yaw, pitch) = projectile.rotation();
        self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::Spawn {
            entity_id: projectile.entity_id,
            uuid: Uuid::from_u128(0xA000_0000_0000_0000 | u128::from(projectile.entity_id as u32)),
            entity_type: projectile.kind.entity_type(),
            position: projectile.position(),
            velocity: projectile.velocity,
            yaw,
            pitch,
            data: self.entity_id,
        }))
    }

    /// Tres normales para la desviación del disparo.
    fn gaussians(&self) -> [f64; 3] {
        let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        [world.random_gaussian(), world.random_gaussian(), world.random_gaussian()]
    }

    // ---------- Experiencia ----------

    /// Reparación (`ExperienceOrb.repairPlayerItems`): solo repara piezas EQUIPADAS
    /// (armadura, mano principal y mano secundaria), nunca el resto de la mochila.
    fn mend_with_experience(&mut self, xp: i32) -> Result<i32, SessionError> {
        if xp <= 0 {
            return Ok(xp.max(0));
        }
        let main_hand = inventory::HOTBAR_MENU_START + self.inventory.selected();
        let order = [5, 6, 7, 8, main_hand, inventory::OFFHAND_MENU_SLOT];
        let mut best: Option<(usize, i32)> = None;
        for slot in order {
            let stack = self.inventory.slot(slot);
            if stack.is_empty() || stack.enchantment_level("mending") <= 0 {
                continue;
            }
            let missing = stack.damage();
            if missing <= 0 {
                continue;
            }
            if best.is_none_or(|(_, damage)| missing > damage) {
                best = Some((slot, missing));
            }
        }
        let Some((slot, missing)) = best else {
            return Ok(xp);
        };
        let (repaired, spent) = enchantments::mending_repair(xp, missing);
        if repaired <= 0 {
            return Ok(xp);
        }
        let stack = self.inventory.slot(slot).with_damage(missing - repaired);
        self.inventory.set_slot(slot, stack);
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: slot as i16,
            item: stack,
        })?;
        self.sync_equipment()?;
        Ok(xp - spent)
    }

    /// Suma puntos (de un orbe) con su sonido y el de subir de nivel cada cinco.
    fn add_experience(&mut self, points: i32) -> Result<(), SessionError> {
        // Una sola experiencia: la del progreso de la fase 6, que se guarda con el jugador.
        let before = self.phase6.extras.experience.level;
        self.phase6.extras.experience.add_points(points);
        self.phase6.dirty = true;
        let after = self.phase6.extras.experience.level;
        self.send_experience()?;
        if after > before && after % 5 == 0 {
            self.sound_here("minecraft:entity.player.levelup", SoundSource::Players, 1.0)?;
        }
        Ok(())
    }

    /// Recoge un orbe cada dos tics y las flechas clavadas junto a los pies.
    fn collect_orbs_and_arrows(&mut self) -> Result<(), SessionError> {
        let Some(feet) = self.feet() else {
            return Ok(());
        };
        let ready = self.combat.orb_clock.elapsed() >= Duration::from_millis(u64::from(xp::PICKUP_DELAY_TICKS) * 50);
        let (orbs, arrows) = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            let orbs = if ready { world.take_orbs_touching(feet, 1) } else { Vec::new() };
            let arrows = if self.creative { Vec::new() } else { world.take_arrows_near(feet) };
            (orbs, arrows)
        };
        for orb in orbs {
            self.combat.orb_clock = Instant::now();
            self.broadcast_packet(&ClientboundPacket::TakeItem {
                item_id: orb.entity_id,
                player_id: self.entity_id,
                amount: 1,
            })?;
            self.broadcast_packet(&ClientboundPacket::RemoveEntities { ids: vec![orb.entity_id] })?;
            self.sound_here("minecraft:entity.experience_orb.pickup", SoundSource::Players, 1.0)?;
            let left = self.mend_with_experience(orb.value)?;
            self.add_experience(left)?;
        }
        for arrow in arrows {
            let stack = ItemStack::one(item_id_of("arrow"));
            if !self.give_item(stack)? {
                if let Some(position) = self.feet_block() {
                    self.spawn_drop(position, stack)?;
                }
            }
            self.broadcast_packet(&ClientboundPacket::TakeItem {
                item_id: arrow,
                player_id: self.entity_id,
                amount: 1,
            })?;
            self.broadcast_packet(&ClientboundPacket::RemoveEntities { ids: vec![arrow] })?;
        }
        Ok(())
    }

    // ---------- Muerte, entrada y bloques ----------

    /// Al morir: la experiencia cae en orbes (salvo `keep_inventory`), los efectos se van
    /// y sale la pantalla de muerte.
    fn on_combat_death(&mut self, message: &str, keep_inventory: bool) -> Result<(), SessionError> {
        self.stop_using()?;
        self.set_fall_flying(false)?;
        self.combat.sprinting = false;
        if self.combat.absorption > 0.0 {
            self.combat.absorption = 0.0;
            self.send_absorption()?;
        }
        for effect in self.combat.effects.clear() {
            self.send(&ClientboundPacket::Combat(CombatPacket::RemoveEffect {
                entity_id: self.entity_id,
                effect: effect.0,
            }))?;
        }
        if !keep_inventory {
            let drop = self.phase6.extras.experience.death_drop();
            self.phase6.extras.experience = Experience::default();
            self.phase6.dirty = true;
            self.send_experience()?;
            if drop > 0 {
                if let Some(feet) = self.feet() {
                    let entities = self.entities;
                    let orbs = self
                        .world
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .award_experience((feet.0, feet.1 + 0.5, feet.2), drop, || entities.allocate_entity_id());
                    for orb in orbs {
                        self.broadcast_packet(&orb_packet(&orb))?;
                    }
                }
            }
        }
        self.send(&ClientboundPacket::Combat(CombatPacket::CombatKill {
            player_id: self.entity_id,
            message: message.to_owned(),
        }))
    }

    /// A quien entra: su experiencia y los proyectiles y orbes que ya hay.
    fn send_combat_world(&mut self) -> Result<(), SessionError> {
        self.send_experience()?;
        let (projectiles, orbs) = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            (world.projectiles().to_vec(), world.orbs().to_vec())
        };
        for projectile in projectiles {
            let (yaw, pitch) = projectile.rotation();
            self.send(&ClientboundPacket::Combat(CombatPacket::Spawn {
                entity_id: projectile.entity_id,
                uuid: Uuid::from_u128(0xA000_0000_0000_0000 | u128::from(projectile.entity_id as u32)),
                entity_type: projectile.kind.entity_type(),
                position: projectile.position(),
                velocity: projectile.velocity,
                yaw,
                pitch,
                data: projectile.shooter.entity_id().unwrap_or(0),
            }))?;
        }
        for orb in orbs {
            self.send(&orb_packet(&orb))?;
        }
        Ok(())
    }

    /// Tras romper un bloque: los demás ven los trozos y oyen el sonido, la herramienta
    /// se gasta y las menas sueltan experiencia.
    fn after_block_broken(&mut self, position: BlockCoord, state: i32, held_item: Option<i32>, harvested: bool) -> Result<(), SessionError> {
        self.broadcast_except(&ClientboundPacket::Combat(CombatPacket::LevelEvent {
            event: combat_packets::LEVEL_EVENT_BLOCK_BREAK,
            position,
            data: state,
        }))?;
        if self.creative {
            return Ok(());
        }
        let instant = survival::break_time_of(state, self.dig()).is_some_and(|time| time.is_zero());
        let silk_touch = self.inventory.held().enchantment_level("silk_touch") > 0;
        if let Some(item) = held_item {
            let wear = weapons::weapon_stats(item).wear_per_block;
            if wear > 0 && !instant {
                let slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
                self.wear_slot(slot, wear, combat_packets::EVENT_MAINHAND_BREAK)?;
            }
        }
        // `DropExperienceBlock`: con Toque de seda la mena cae entera y no suelta XP.
        if harvested && !silk_touch {
            let points = self.block_drops.map_or(0, |tables| tables.experience(state, held_item));
            if points > 0 {
                let entities = self.entities;
                let at = (f64::from(position.x) + 0.5, f64::from(position.y) + 0.5, f64::from(position.z) + 0.5);
                let orbs = self
                    .world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .award_experience(at, points, || entities.allocate_entity_id());
                for orb in orbs {
                    self.broadcast_packet(&orb_packet(&orb))?;
                }
            }
        }
        Ok(())
    }

    /// Tras colocar un bloque: los demás oyen el sonido de su material.
    fn after_block_placed(&mut self, position: BlockCoord, item_id: i32) -> Result<(), SessionError> {
        self.broadcast_except(&ClientboundPacket::Combat(CombatPacket::Sound {
            name: crate::domain::block_sounds::place_sound(item_name(item_id)),
            source: SoundSource::Blocks,
            position: (f64::from(position.x) + 0.5, f64::from(position.y) + 0.5, f64::from(position.z) + 0.5),
            volume: 1.0,
            pitch: 0.8,
            seed: 0,
        }))
    }
}
