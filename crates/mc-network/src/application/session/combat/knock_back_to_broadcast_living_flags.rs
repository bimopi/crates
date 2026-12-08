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

    /// Empuje del golpe recibido: la sesión manda la nueva velocidad a su cliente.
    fn knock_back(&mut self, feet: (f64, f64, f64), damage: &PlayerDamage) -> Result<(), SessionError> {
        let pieces = [
            self.inventory.armor(0),
            self.inventory.armor(1),
            self.inventory.armor(2),
            self.inventory.armor(3),
        ];
        let mut resistance = f64::from(armor::totals(&pieces).knockback_resistance);
        if damage.kind.is_explosion() {
            resistance += f64::from(enchantments::blast_knockback_resistance(
                self.armor_enchants().blast_protection,
            ));
            resistance = resistance.clamp(0.0, 1.0);
        }
        let (xd, zd) = match damage.source {
            Some((sx, _, sz)) => (sx - feet.0, sz - feet.2),
            None => (0.0, 0.0),
        };
        let mut velocity =
            combat_rules::knockback((0.0, 0.0, 0.0), self.sent_on_ground, combat_rules::BASE_KNOCKBACK, xd, zd, resistance);
        if let Some((power, (px, pz))) = damage.extra_push {
            velocity = combat_rules::knockback(velocity, self.sent_on_ground, power, px, pz, resistance);
        }
        // `ServerPlayer.indicateDamage`: la flecha roja de la pantalla apunta al golpe.
        let hurt_dir = (zd.atan2(xd).to_degrees() as f32) - self.sent_yaw;
        self.send(&ClientboundPacket::Combat(CombatPacket::HurtAnimation {
            entity_id: self.entity_id,
            yaw: hurt_dir,
        }))?;
        self.send(&ClientboundPacket::Combat(CombatPacket::Motion {
            entity_id: self.entity_id,
            velocity,
        }))
    }

    /// Gasta la armadura puesta con el golpe recibido (`hurtArmor`).
    fn wear_armor(&mut self, damage: f32) -> Result<(), SessionError> {
        let wear = armor::wear_from_damage(damage);
        if wear <= 0 {
            return Ok(());
        }
        let events = [
            combat_packets::EVENT_FEET_BREAK,
            combat_packets::EVENT_LEGS_BREAK,
            combat_packets::EVENT_CHEST_BREAK,
            combat_packets::EVENT_HEAD_BREAK,
        ];
        for (index, event) in events.into_iter().enumerate() {
            let stack = self.inventory.armor(index);
            if stack.is_empty() || armor::armor_piece(stack.item_id).is_none() {
                continue;
            }
            self.wear_slot(8 - index, wear, event)?;
        }
        Ok(())
    }

    /// Niveles de protección de la armadura puesta, sumados por tipo.
    fn armor_enchants(&self) -> ArmorEnchants {
        let mut armor = ArmorEnchants::default();
        for index in 0..4 {
            let stack = self.inventory.armor(index);
            armor.protection += stack.enchantment_level("protection");
            armor.fire_protection += stack.enchantment_level("fire_protection");
            armor.blast_protection += stack.enchantment_level("blast_protection");
            armor.projectile_protection += stack.enchantment_level("projectile_protection");
            armor.feather_falling += stack.enchantment_level("feather_falling");
        }
        armor
    }

    /// Puntos de `damage_protection` para este tipo de daño, antes del tope de 20.
    fn protection_points(&self, kind: DamageKind) -> i32 {
        enchantments::protection_points(kind, self.armor_enchants())
    }

    /// Espinas: cada pieza tira su dado. Si sale, daña al atacante y gasta 2 de la pieza.
    fn apply_thorns(&mut self, attacker: i32) -> Result<(), SessionError> {
        if attacker == self.entity_id {
            return Ok(());
        }
        let events = [
            combat_packets::EVENT_FEET_BREAK,
            combat_packets::EVENT_LEGS_BREAK,
            combat_packets::EVENT_CHEST_BREAK,
            combat_packets::EVENT_HEAD_BREAK,
        ];
        for (index, event) in events.into_iter().enumerate() {
            let level = self.inventory.armor(index).enchantment_level("thorns");
            if level <= 0 || self.durability_roll() >= enchantments::thorns_chance(level) {
                continue;
            }
            let amount = enchantments::thorns_damage(self.durability_roll());
            self.reflect_thorns(attacker, amount)?;
            self.wear_slot(8 - index, 2, event)?;
        }
        Ok(())
    }

    /// El daño de Espinas es `minecraft:thorns`, que aquí viaja como magia (atraviesa armadura).
    fn reflect_thorns(&mut self, attacker: i32, amount: f32) -> Result<(), SessionError> {
        let mob = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.mob(attacker)
        };
        if mob.is_some() {
            let mut hit = MobHit::new(amount, DamageKind::Magic);
            hit.player = Some(self.entity_id);
            hit.source = self.feet();
            let hurt = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hurt_mob(attacker, hit);
            if let Some(hurt) = hurt {
                self.announce_mob_hurt(&hurt, DamageKind::Magic, Some(self.entity_id))?;
            }
            return Ok(());
        }
        let name = self
            .entities
            .get(attacker)
            .map(|player| player.name)
            .unwrap_or_else(|| "alguien".into());
        let mut damage = PlayerDamage::new(amount, format!("{name} fue asesinado por espinas"))
            .with_kind(DamageKind::Magic);
        damage.attacker = Some(self.entity_id);
        damage.source = self.feet();
        self.entities.enqueue_damage(attacker, damage);
        Ok(())
    }

    /// Tiro en `[0, 1)` para Irrompibilidad.
    fn durability_roll(&mut self) -> f64 {
        let mut state = self.combat.durability_rng;
        if state == 0 {
            state = 0x9E37_79B9_7F4A_7C15 ^ (self.entity_id as u64).max(1);
        }
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        self.combat.durability_rng = state;
        let bits = state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11;
        (bits as f64) / ((1u64 << 53) as f64)
    }

    /// Gasta la pila de una casilla de menú y avisa si se rompe.
    fn wear_slot(&mut self, menu_slot: usize, amount: i32, break_event: i8) -> Result<(), SessionError> {
        let stack = self.inventory.slot(menu_slot);
        let level = stack.enchantment_level("unbreaking");
        let armor_piece = armor::armor_piece(stack.item_id).is_some();
        let amount = crate::domain::combat::enchantments::apply_unbreaking(amount, level, armor_piece, || {
            self.durability_roll()
        });
        let used = durability::wear(stack, amount);
        if used.stack == stack {
            return Ok(());
        }
        self.inventory.set_slot(menu_slot, used.stack);
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: menu_slot as i16,
            item: used.stack,
        })?;
        if used.broke {
            self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::EntityEvent {
                entity_id: self.entity_id,
                event: break_event,
            }))?;
            self.sound_here("minecraft:entity.item.break", SoundSource::Players, 0.9)?;
            if self.combat.using.is_some_and(|using| using.menu_slot == menu_slot) {
                self.stop_using()?;
            }
        }
        self.sync_equipment()
    }

    /// ¿Hay un escudo alzado desde hace al menos 5 tics?
    fn shield_raised(&self) -> bool {
        self.combat.using.is_some_and(|using| {
            using.kind == UseKind::Shield
                && using.started.elapsed() >= Duration::from_millis(u64::from(shield::BLOCK_DELAY_TICKS) * 50)
        })
    }

    /// El escudo paró un golpe: se gasta, suena y, si era un hacha, se desactiva.
    fn shield_blocked(&mut self, blocked: f32, disables_seconds: f32) -> Result<(), SessionError> {
        let Some(using) = self.combat.using else {
            return Ok(());
        };
        self.sound_here("minecraft:item.shield.block", SoundSource::Players, 1.0)?;
        if !self.creative {
            let event = if using.hand == 1 {
                combat_packets::EVENT_OFFHAND_BREAK
            } else {
                combat_packets::EVENT_MAINHAND_BREAK
            };
            self.wear_slot(using.menu_slot, shield::wear_from_block(blocked), event)?;
        }
        let ticks = shield::disable_ticks(disables_seconds);
        if ticks > 0 {
            self.stop_using()?;
            self.combat.shield_ready_at = Some(Instant::now() + Duration::from_millis(u64::from(ticks) * 50));
            self.send(&ClientboundPacket::Combat(CombatPacket::Cooldown {
                group: "minecraft:shield",
                ticks: ticks as i32,
            }))?;
            self.sound_here("minecraft:item.shield.break", SoundSource::Players, 1.0)?;
        }
        Ok(())
    }

    /// La perla de ender llega: el jugador aparece donde cayó, sin aviso en el chat.
    fn pearl_teleport(&mut self, to: (f64, f64, f64)) -> Result<(), SessionError> {
        self.fall_distance = 0.0;
        self.ensure_chunks(to.0, to.2)?;
        self.send_position(to.0, to.1, to.2, self.sent_yaw, self.sent_pitch)?;
        self.remember_motion(Some(to), None, true);
        self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::EntityEvent {
            entity_id: self.entity_id,
            event: combat_packets::EVENT_TELEPORT,
        }))
    }

    /// Resistencia al fuego anula la lava y el fuego; Respiración acuática, el ahogo.
    fn hazard_immune(&self, hazard: Hazard) -> bool {
        match hazard {
            Hazard::Lava | Hazard::Fire => self.combat.effects.get(Effect::FIRE_RESISTANCE).is_some(),
            Hazard::Drown => self.combat.effects.get(Effect::WATER_BREATHING).is_some(),
        }
    }

    // ---------- Tic del jugador ----------

    /// Lo que avanza con el tiempo: efectos, pociones, orbes y flechas que recoger.
    fn tick_combat(&mut self) -> Result<(), SessionError> {
        if !self.joined {
            return Ok(());
        }
        let vulnerable = !self.creative && !self.dead;
        if self.combat.vulnerable != Some(vulnerable) {
            self.combat.vulnerable = Some(vulnerable);
            self.entities.set_vulnerable(self.entity_id, vulnerable);
        }
        let hurt_ticks = (self.combat.hurt_clock.elapsed().as_millis() / 50) as i32;
        if hurt_ticks > 0 {
            self.combat.hurt.tick(hurt_ticks);
            self.combat.hurt_clock += Duration::from_millis(hurt_ticks as u64 * 50);
        }
        if let Some(feet) = self.feet() {
            if let Some(last) = self.combat.last_feet {
                let (dx, dz) = (feet.0 - last.0, feet.2 - last.2);
                self.combat.horizontal_speed_sq = dx * dx + dz * dz;
            }
            self.combat.last_feet = Some(feet);
        }
        if self.dead {
            return Ok(());
        }
        self.tick_effects()?;
        self.tick_item_use()?;
        self.collect_orbs_and_arrows()
    }

    fn tick_effects(&mut self) -> Result<(), SessionError> {
        let whole = (self.combat.effect_clock.elapsed().as_millis() / 50) as u32;
        if whole == 0 {
            return Ok(());
        }
        self.combat.effect_clock += Duration::from_millis(u64::from(whole) * 50);
        if self.combat.effects.is_empty() {
            return Ok(());
        }
        for _ in 0..whole.min(40) {
            let tick = self.combat.effects.tick(self.vitals.health, survival::MAX_HEALTH, self.combat.absorption);
            for effect in &tick.expired {
                if *effect == Effect::ABSORPTION {
                    self.combat.absorption = 0.0;
                    self.send_absorption()?;
                }
                self.send(&ClientboundPacket::Combat(CombatPacket::RemoveEffect {
                    entity_id: self.entity_id,
                    effect: effect.0,
                }))?;
            }
            if self.creative {
                continue;
            }
            if tick.heal > 0.0 {
                self.vitals.health = (self.vitals.health + tick.heal).min(survival::MAX_HEALTH);
                self.send_health()?;
            }
            if tick.poison > 0.0 {
                self.receive_damage(PlayerDamage::new(tick.poison, format!("{} murió envenenado", self.player_name)).with_kind(DamageKind::Magic))?;
            }
            if tick.wither > 0.0 {
                self.receive_damage(PlayerDamage::new(tick.wither, format!("{} se marchitó", self.player_name)).with_kind(DamageKind::Wither))?;
            }
            if tick.exhaustion > 0.0 {
                self.note_exhaustion(tick.exhaustion)?;
            }
            if self.dead {
                break;
            }
        }
        Ok(())
    }

    /// Da un efecto al jugador y avisa a su cliente. Los instantáneos se aplican ya.
    fn give_effect(&mut self, effect: EffectInstance) -> Result<(), SessionError> {
        if let Some(instant) = effects::instant(effect.effect, effect.amplifier) {
            return match instant {
                effects::Instant::Heal(amount) => {
                    self.vitals.health = (self.vitals.health + amount).min(survival::MAX_HEALTH);
                    self.send_health()
                }
                effects::Instant::Harm(amount) => self.receive_damage(
                    PlayerDamage::new(amount, format!("{} murió por magia", self.player_name)).with_kind(DamageKind::Magic),
                ),
                effects::Instant::Feed { nutrition, saturation } => {
                    survival::eat(&mut self.vitals, nutrition, saturation);
                    self.send_health()
                }
            };
        }
        let Some(active) = self.combat.effects.add(effect) else {
            return Ok(());
        };
        if active.effect == Effect::ABSORPTION {
            let amount = ActiveEffects::absorption_on_start(active.amplifier);
            if amount > self.combat.absorption {
                self.combat.absorption = amount;
                self.send_absorption()?;
            }
        }
        self.send(&ClientboundPacket::Combat(CombatPacket::UpdateEffect {
            entity_id: self.entity_id,
            effect: active.effect.0,
            amplifier: active.amplifier,
            duration: active.duration,
            flags: active.flags(),
        }))
    }

    fn send_absorption(&mut self) -> Result<(), SessionError> {
        self.send(&ClientboundPacket::Combat(CombatPacket::EntityData {
            entity_id: self.entity_id,
            values: vec![(DATA_PLAYER_ABSORPTION, DataValue::Float(self.combat.absorption))],
        }))
    }

    /// Efectos de la comida que se acaba de comer (manzana de oro, carne podrida, fruta chorus...).
    fn apply_food_effects(&mut self, item_id: i32) -> Result<(), SessionError> {
        let name = item_name(item_id);
        for food in food_effects::food_effects(name) {
            let roll = (self.entity_id as u64)
                .wrapping_mul(6364136223846793005)
                .wrapping_add(self.combat.attack_reset.elapsed().as_nanos() as u64);
            if food.chance >= 1.0 || ((roll >> 33) % 1000) as f32 / 1000.0 < food.chance {
                self.give_effect(food.effect)?;
            }
        }
        if name == "chorus_fruit" {
            let destination = self.feet().and_then(|feet| {
                self.world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .find_chorus_teleport(feet)
            });
            if let Some(to) = destination {
                self.sound_here("minecraft:item.chorus_fruit.teleport", SoundSource::Players, 1.0)?;
                self.pearl_teleport(to)?;
                self.sound_here("minecraft:item.chorus_fruit.teleport", SoundSource::Players, 1.0)?;
            }
        }
        Ok(())
    }

    // ---------- Objetos de uso: arco, pociones, escudo y lanzables ----------

    /// Clic derecho con un objeto de combate. Devuelve si lo era (y ya se atendió).
    fn use_combat_item(&mut self, hand: i32, menu_slot: usize, yaw: f32, pitch: f32) -> Result<bool, SessionError> {
        let stack = self.inventory.slot(menu_slot);
        if stack.is_empty() {
            return Ok(false);
        }
        let name = item_name(stack.item_id);
        if let Some(kind) = ProjectileKind::from_item_name(name) {
            self.throw(kind, menu_slot, yaw, pitch)?;
            return Ok(true);
        }
        let kind = match name {
            "bow" => {
                if !self.creative && self.find_arrows().is_none() {
                    return Ok(true);
                }
                UseKind::Bow
            }
            "potion" | "milk_bucket" => UseKind::Drink,
            "shield" => {
                if self.combat.shield_ready_at.is_some_and(|ready| Instant::now() < ready) {
                    return Ok(true);
                }
                UseKind::Shield
            }
            _ => return Ok(false),
        };
        self.combat.using = Some(ItemUse {
            kind,
            menu_slot,
            hand,
            item_id: stack.item_id,
            started: Instant::now(),
        });
        self.broadcast_living_flags(true, hand)?;
        Ok(true)
    }

    /// Banderas de uso del jugador (`DATA_LIVING_ENTITY_FLAGS`): los demás ven el arco
    /// tenso o el escudo alzado.
    fn broadcast_living_flags(&mut self, using: bool, hand: i32) -> Result<(), SessionError> {
        let flags = if using { 1 | if hand == 1 { 2 } else { 0 } } else { 0 };
        self.broadcast_except(&ClientboundPacket::Combat(CombatPacket::EntityData {
            entity_id: self.entity_id,
            values: vec![(DATA_LIVING_FLAGS, DataValue::Byte(flags))],
        }))
    }

    // ---------- Élitros (`fall_flying`) y cohetes ----------

    fn has_usable_elytra(&self) -> bool {
        let chest = self.inventory.armor(2);
        !chest.is_empty()
            && item_name(chest.item_id) == "elytra"
            && (!chest.is_damageable() || chest.damage() < chest.max_damage().saturating_sub(1))
    }

    fn set_fall_flying(&mut self, active: bool) -> Result<(), SessionError> {
        if self.combat.fall_flying == active {
            return Ok(());
        }
        self.combat.fall_flying = active;
        if !active {
            self.combat.glide_ticks = 0;
            self.combat.glide_velocity = (0.0, 0.0, 0.0);
        }
        let flags = if active { combat_packets::FLAG_FALL_FLYING } else { 0 };
        self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::EntityData {
            entity_id: self.entity_id,
            values: vec![(0, DataValue::Byte(flags))],
        }))
    }

    fn try_start_fall_flying(&mut self) -> Result<(), SessionError> {
        if self.dead
            || self.sent_on_ground
            || self.flying
            || self.combat.effects.get(Effect::LEVITATION).is_some()
            || !self.has_usable_elytra()
        {
            return self.set_fall_flying(false);
        }
        let in_liquid = self.feet().is_some_and(|(x, y, z)| {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.body_in_water(x, y, z) || world.body_in_lava(x, y, z)
        });
        if in_liquid {
            return self.set_fall_flying(false);
        }
        self.set_fall_flying(true)
    }

    fn wear_elytra_chest(&mut self) -> Result<(), SessionError> {
        const CHEST_MENU_SLOT: usize = 6;
        let stack = self.inventory.slot(CHEST_MENU_SLOT);
        if stack.is_empty() || item_name(stack.item_id) != "elytra" || !stack.is_damageable() {
            return Ok(());
        }
        let cost = enchantments::apply_unbreaking(
            1,
            stack.enchantment_level("unbreaking"),
            false,
            || self.durability_roll(),
        );
        if cost <= 0 {
            return Ok(());
        }
        let cap = (stack.max_damage() - 1).max(0);
        let next_dmg = (stack.damage() + cost).min(cap);
        if next_dmg == stack.damage() {
            return Ok(());
        }
        let updated = stack.with_damage(next_dmg);
        self.inventory.set_slot(CHEST_MENU_SLOT, updated);
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: CHEST_MENU_SLOT as i16,
            item: updated,
        })?;
        if next_dmg >= cap {
            self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::EntityEvent {
                entity_id: self.entity_id,
                event: combat_packets::EVENT_CHEST_BREAK,
            }))?;
            self.sound_here("minecraft:entity.item.break", SoundSource::Players, 0.9)?;
            self.set_fall_flying(false)?;
        }
        self.sync_equipment()
    }

    fn step_fall_flying_move(
        &mut self,
        from: (f64, f64, f64),
        to: (f64, f64, f64),
        on_ground: bool,
    ) -> Result<(), SessionError> {
        if !self.combat.fall_flying {
            return Ok(());
        }
        let still = !self.dead
            && !on_ground
            && !self.flying
            && self.combat.effects.get(Effect::LEVITATION).is_none()
            && self.has_usable_elytra();
        if !still {
            return self.set_fall_flying(false);
        }
        let dx = to.0 - from.0;
        let dy = to.1 - from.1;
        let dz = to.2 - from.2;
        let before_h = self.combat.glide_velocity.0.hypot(self.combat.glide_velocity.2);
        let after_h = dx.hypot(dz);
        if before_h - after_h > 0.3 {
            let dir_x = self.combat.glide_velocity.0 / before_h.max(1e-6);
            let dir_z = self.combat.glide_velocity.2 / before_h.max(1e-6);
            let hit_wall = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .blocks_body(to.0 + dir_x * 0.25, to.1, to.2 + dir_z * 0.25);
            if hit_wall {
                let damage = projectiles::fly_into_wall_damage(before_h, after_h);
                if damage > 0.0 {
                    let sound = if damage as i32 > 4 {
                        "minecraft:entity.player.big_fall"
                    } else {
                        "minecraft:entity.player.small_fall"
                    };
                    self.sound_here(sound, SoundSource::Players, 1.0)?;
                    self.receive_damage(
                        PlayerDamage::new(
                            damage,
                            format!("{} experimentó energía cinética", self.player_name),
                        )
                        .with_kind(DamageKind::FlyIntoWall),
                    )?;
                }
            }
        }
        self.combat.glide_velocity = (dx, dy, dz);
        if !self.creative && !self.dead {
            self.combat.glide_ticks = self.combat.glide_ticks.saturating_add(1);
            if self.combat.glide_ticks % 20 == 0 {
                self.wear_elytra_chest()?;
            }
        }
        Ok(())
    }

    fn boost_firework(&mut self, menu_slot: usize) -> Result<bool, SessionError> {
        if self.dead || !self.combat.fall_flying {
            return Ok(false);
        }
        let stack = self.inventory.slot(menu_slot);
        if stack.is_empty() || item_name(stack.item_id) != "firework_rocket" {
            return Ok(false);
        }
        let Some(feet) = self.feet() else {
            return Ok(false);
        };
        let look = projectiles::launch_velocity(self.sent_yaw, self.sent_pitch, 1.0);
        let boosted = projectiles::firework_boost(self.combat.glide_velocity, look);
        self.combat.glide_velocity = boosted;
        let rocket_id = self.entities.allocate_entity_id();
        let roll = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .roll(13) as u32;
        let remaining_ticks = projectiles::firework_lifetime(stack.firework_flight(), roll);
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .spawn_attached_firework(projectiles::AttachedFirework {
                entity_id: rocket_id,
                owner: self.entity_id,
                remaining_ticks,
            });
        self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::Spawn {
            entity_id: rocket_id,
            uuid: Uuid::from_u128(0xC000_0000_0000_0000 | u128::from(rocket_id as u32)),
            entity_type: projectiles::FIREWORK_ROCKET_ENTITY_TYPE,
            position: feet,
            velocity: boosted,
            yaw: 0.0,
            pitch: 0.0,
            data: self.entity_id,
        }))?;
        self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::EntityData {
            entity_id: rocket_id,
            values: vec![
                (8, DataValue::Item(stack.with_count(1))),
                (9, DataValue::OptionalUnsignedInt(Some(self.entity_id))),
                (10, DataValue::Bool(true)),
            ],
        }))?;
        self.send(&ClientboundPacket::Combat(CombatPacket::Motion {
            entity_id: self.entity_id,
            velocity: boosted,
        }))?;
        self.sound_here("minecraft:entity.firework_rocket.launch", SoundSource::Neutral, 1.0)?;
        if !self.creative {
            self.consume_slot(menu_slot)?;
        }
        Ok(true)
    }
}
