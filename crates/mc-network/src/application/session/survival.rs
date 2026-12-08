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
    fn exhaust_from_move(
        &mut self,
        from: (f64, f64, f64),
        to: (f64, f64, f64),
    ) -> Result<(), SessionError> {
        if self.creative || self.flying {
            return Ok(());
        }
        let horizontal = (to.0 - from.0).hypot(to.2 - from.2).min(1.0);
        let mut amount = if horizontal > 0.23 {
            horizontal * 0.1
        } else {
            0.0
        };
        let rise = to.1 - from.1;
        if (0.25..1.25).contains(&rise) {
            amount += if horizontal > 0.23 { 0.2 } else { 0.05 };
        }
        self.note_exhaustion(amount as f32)
    }

    fn note_fall(
        &mut self,
        from: (f64, f64, f64),
        to: (f64, f64, f64),
    ) -> Result<(), SessionError> {
        if self.creative
            || self.flying
            || self.dead
            || self.combat.effects.get(Effect::SLOW_FALLING).is_some()
        {
            self.fall_distance = 0.0;
            return Ok(());
        }
        let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        let fall_damage_rule = world.game_rules().bool("fall_damage");
        if world.body_in_water(to.0, to.1, to.2) || world.body_in_lava(to.0, to.1, to.2) {
            drop(world);
            self.fall_distance = 0.0;
            return Ok(());
        }
        let supported = world.supports_body(to.0, to.1, to.2);
        drop(world);
        let safe_distance = survival::SAFE_FALL_DISTANCE
            + self
                .combat
                .effects
                .amplifier(Effect::JUMP_BOOST)
                .map_or(0.0, |amp| (amp.max(0) + 1) as f32);
        let descended = (from.1 - to.1) as f32;
        if self.combat.fall_flying && to.1 - from.1 > -0.5 && self.fall_distance > 1.0 {
            self.fall_distance = 1.0;
        }
        let (distance, damage) =
            survival::step_fall_from(self.fall_distance, descended, supported, safe_distance);
        self.fall_distance = distance;
        if damage > 0.0 && fall_damage_rule {
            // Pasa por `receive_damage` (`DamageKind::Fall`) para aplicar Caída de pluma,
            // Protección, Resistencia, Absorción y emitir `DamageEvent`.
            self.receive_damage(
                PlayerDamage::new(damage, format!("{} cayó desde muy alto", self.player_name))
                    .with_kind(DamageKind::Fall),
            )?;
        }
        Ok(())
    }

    fn apply_void(&mut self, ticks: i32) -> Result<(), SessionError> {
        let Some((_, y, _)) = self.feet() else {
            return Ok(());
        };
        if !survival::in_void(y) {
            return Ok(());
        }
        // `Entity.onBelowWorld`: 4 de daño por golpe, sujeto al enfriamiento de daño
        // (cada 10 tics), y afecta también a creativo (`DamageKind::OutOfWorld`).
        for _ in 0..ticks {
            self.receive_damage(
                PlayerDamage::new(
                    survival::VOID_DAMAGE_PER_TICK,
                    format!("{} cayó al vacío", self.player_name),
                )
                .with_kind(DamageKind::OutOfWorld),
            )?;
            if self.dead {
                break;
            }
        }
        Ok(())
    }

    fn note_exhaustion(&mut self, amount: f32) -> Result<(), SessionError> {
        if self.creative || amount <= 0.0 {
            return Ok(());
        }
        let difficulty = self.difficulty();
        let before = (self.vitals.health, self.vitals.food, self.vitals.saturation);
        survival::add_exhaustion(&mut self.vitals, amount, difficulty);
        if (self.vitals.health, self.vitals.food, self.vitals.saturation) != before {
            self.send_health()?;
        }
        if self.vitals.health <= 0.0 {
            self.die()?;
        }
        Ok(())
    }

    fn tick_survival(&mut self) -> Result<(), SessionError> {
        if !self.joined {
            return Ok(());
        }
        self.tick_combat()?;
        for damage in self.entities.take_damage(self.entity_id) {
            self.receive_damage(damage)?;
        }
        self.autosave_player();
        let elapsed = self.vitals_at.elapsed();
        let whole = elapsed.as_millis() / 50;
        let ticks = i32::try_from(whole).unwrap_or(40).min(40);
        // Solo se consume el tiempo de los tics enteros: el resto cuenta para el siguiente.
        // Antes se tiraba, y como esto corre tras cada paquete (a menudo cada <50 ms), el
        // hambre, el ahogo y el vacío avanzaban más lentos que en vanilla. Tras una pausa
        // larga (más del tope) se descarta lo atrasado.
        if whole > 40 {
            self.vitals_at = Instant::now();
        } else {
            self.vitals_at += Duration::from_millis(whole as u64 * 50);
        }
        if ticks > 0 && !self.dead && !self.creative {
            let (difficulty, natural_regen) = {
                let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
                (
                    world.difficulty(),
                    world.game_rules().bool("natural_health_regeneration"),
                )
            };
            let before = (self.vitals.health, self.vitals.food, self.vitals.saturation);
            survival::tick_vitals_with_rules(&mut self.vitals, ticks, difficulty, natural_regen);
            if self.vitals.health <= 0.0 {
                self.die_with(format!("{} murió de hambre", self.player_name))?;
            } else if (self.vitals.health, self.vitals.food, self.vitals.saturation) != before {
                self.send_health()?;
            }
            self.burn_in_fire(ticks)?;
            self.apply_hazards(ticks)?;
        }
        if ticks > 0 && !self.dead {
            self.apply_void(ticks)?;
        }
        if self.dead {
            return Ok(());
        }
        if let Some((x, y, z)) = self.feet() {
            self.collect_drops(x, y, z)?;
        }
        Ok(())
    }

    fn die(&mut self) -> Result<(), SessionError> {
        self.die_with(format!("{} murió", self.player_name))
    }

    fn die_with(&mut self, text: String) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        let (keep_inventory, show_death_messages) = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            (
                world.game_rules().bool("keep_inventory"),
                world.game_rules().bool("show_death_messages"),
            )
        };
        self.on_combat_death(&text, keep_inventory)?;
        if !keep_inventory {
            self.drop_inventory()?;
        }
        self.dead = true;
        self.using_item = None;
        self.vitals.health = 0.0;
        self.breath.fire_ticks = 0;
        self.fall_distance = 0.0;
        self.send_health()?;
        if show_death_messages {
            self.broadcast_system(text)?;
        }
        Ok(())
    }

    /// Al morir cae todo: armadura, inventario principal, barra rápida y mano
    /// secundaria (casillas de menú 5..=45). El cursor no se toca.
    fn drop_inventory(&mut self) -> Result<(), SessionError> {
        let Some(position) = self.feet_block() else {
            return Ok(());
        };
        let mut dropped = false;
        for menu_slot in 5..=45 {
            let stack = self.inventory.slot(menu_slot);
            if stack.is_empty() {
                continue;
            }
            self.inventory.set_slot(menu_slot, ItemStack::empty());
            if !crate::domain::combat::enchantments::vanishing_destroys(stack.enchantment_level("vanishing_curse"))
            {
                self.spawn_drop(position, stack)?;
            }
            dropped = true;
        }
        if dropped {
            self.send_inventory()?;
            self.sync_equipment()?;
        }
        Ok(())
    }

    fn send_health(&mut self) -> Result<(), SessionError> {
        let (health, food, saturation) = if self.creative && !self.dead {
            (
                Vitals::FULL.health,
                Vitals::FULL.food,
                Vitals::FULL.saturation,
            )
        } else {
            (self.vitals.health, self.vitals.food, self.vitals.saturation)
        };
        self.send(&ClientboundPacket::SetHealth {
            health,
            food,
            saturation,
        })
    }

    /// Ahogo con la cabeza bajo el agua y quemadura dentro de la lava.
    /// El creativo no cuenta. El agua apaga el fuego y anula la caída.
    fn apply_hazards(&mut self, ticks: i32) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        let Some((x, y, z)) = self.feet() else {
            return Ok(());
        };
        let (eyes, wet, lava, drowning_rule, fire_rule) = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            (
                world.eyes_in_water(x, y, z),
                world.body_in_water(x, y, z),
                world.body_in_lava(x, y, z),
                world.game_rules().bool("drowning_damage"),
                world.game_rules().bool("fire_damage"),
            )
        };
        if wet || lava {
            self.fall_distance = 0.0;
        }
        let burn_scale = crate::domain::combat::enchantments::burning_time_scale(
            self.armor_enchants().fire_protection,
        );
        let respiration = self.inventory.armor(3).enchantment_level("respiration");
        for _ in 0..ticks {
            let keep_air = eyes
                && respiration > 0
                && crate::domain::combat::enchantments::respiration_keeps_air(
                    respiration,
                    self.durability_roll(),
                );
            let Some((amount, hazard)) = survival::step_breath_scaled(
                &mut self.breath,
                eyes,
                wet,
                lava,
                burn_scale,
                keep_air,
            ) else {
                continue;
            };
            if self.hazard_immune(hazard) {
                continue;
            }
            let (kind, allowed, message) = match hazard {
                Hazard::Drown => (
                    DamageKind::Drown,
                    drowning_rule,
                    format!("{} se ahogó", self.player_name),
                ),
                Hazard::Lava => (
                    DamageKind::Lava,
                    fire_rule,
                    format!("{} intentó nadar en lava", self.player_name),
                ),
                Hazard::Fire => (
                    DamageKind::OnFire,
                    fire_rule,
                    format!("{} se quemó", self.player_name),
                ),
            };
            if !allowed {
                continue;
            }
            self.receive_damage(PlayerDamage::new(amount, message).with_kind(kind))?;
            if self.dead {
                return Ok(());
            }
        }
        Ok(())
    }
}
