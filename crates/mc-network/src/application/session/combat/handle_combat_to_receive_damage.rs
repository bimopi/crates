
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
    /// Paquetes de combate del cliente.
    fn handle_combat(&mut self, action: CombatAction) -> Result<(), SessionError> {
        if self.state != ProtocolState::Play || !self.joined {
            return Ok(());
        }
        match action {
            CombatAction::Attack { entity_id } => self.attack_entity(entity_id),
            CombatAction::Interact { entity_id, hand, .. } => self.interact_entity(entity_id, hand),
            CombatAction::Punch => {
                // `handlePunch`: el brazo se balancea para los demás y la barra vuelve a cero.
                self.combat.attack_reset = Instant::now();
                self.broadcast_except(&ClientboundPacket::Combat(CombatPacket::Swing {
                    entity_id: self.entity_id,
                    hand: 0,
                    kind: 1,
                    duration: 6,
                }))
            }
            CombatAction::PlayerCommand { action, .. } => {
                match action {
                    combat_packets::COMMAND_START_SPRINTING => self.combat.sprinting = true,
                    combat_packets::COMMAND_STOP_SPRINTING => self.combat.sprinting = false,
                    combat_packets::COMMAND_START_FALL_FLYING => self.try_start_fall_flying()?,
                    _ => {}
                }
                Ok(())
            }
        }
    }

    fn held_weapon(&self) -> WeaponStats {
        let held = self.inventory.held();
        if held.is_empty() {
            WeaponStats::HAND
        } else {
            weapons::weapon_stats(held.item_id)
        }
    }

    fn sound_here(&mut self, name: &'static str, source: SoundSource, pitch: f32) -> Result<(), SessionError> {
        let Some(feet) = self.feet() else {
            return Ok(());
        };
        self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::Sound {
            name,
            source,
            position: feet,
            volume: 1.0,
            pitch,
            seed: i64::from(self.entity_id),
        }))
    }

    /// `ServerboundAttackPacket` → `Player.attack`.
    fn attack_entity(&mut self, target_id: i32) -> Result<(), SessionError> {
        // Espectador no pega (`ServerGamePacketListenerImpl.handleInteract`).
        if self.dead || target_id == self.entity_id || self.server.game_mode == 3 {
            return Ok(());
        }
        let Some(feet) = self.feet() else {
            return Ok(());
        };
        let eye = (feet.0, feet.1 + EYE_HEIGHT, feet.2);
        let popped_frame = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world
                .item_frame(target_id)
                .filter(|frame| {
                    let dx = f64::from(frame.position.x) + 0.5 - eye.0;
                    let dy = f64::from(frame.position.y) + 0.5 - eye.1;
                    let dz = f64::from(frame.position.z) + 0.5 - eye.2;
                    dx * dx + dy * dy + dz * dz <= ATTACK_REACH * ATTACK_REACH
                })
                .and_then(|_| world.take_item_frame(target_id))
        };
        if let Some(frame) = popped_frame {
            self.broadcast_packet(&ClientboundPacket::RemoveEntities {
                ids: vec![frame.entity_id],
            })?;
            return self.spawn_drop(frame.position, frame.item);
        }
        if let Some(pos) = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hit_shulker_bullet(target_id, eye, ATTACK_REACH)
        {
            self.broadcast_packet(&ClientboundPacket::RemoveEntities {
                ids: vec![target_id],
            })?;
            return self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::Sound {
                name: "minecraft:entity.shulker_bullet.hurt",
                source: SoundSource::Hostile,
                position: pos,
                volume: 1.0,
                pitch: 1.0,
                seed: i64::from(target_id),
            }));
        }
        let weapon = self.held_weapon();
        let ticks = self.combat.attack_reset.elapsed().as_secs_f32() * 20.0;
        let strength = combat_rules::attack_strength(ticks, &weapon);
        self.combat.attack_reset = Instant::now();
        let (mob, end_target, player) = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            (world.mob(target_id), world.end_contains(target_id), None::<PlayerSnapshot>)
        };
        let player = match mob {
            Some(_) => player,
            // Solo los jugadores de la misma dimensión.
            None => self.entities.get(target_id).filter(|_| self.same_dimension(target_id)),
        };
        let in_reach = match (&mob, &player) {
            (Some(mob), _) => mob.within(eye, ATTACK_REACH),
            (None, Some(other)) => {
                let (dx, dy, dz) = (other.x - feet.0, other.y - feet.1, other.z - feet.2);
                dx * dx + dy * dy + dz * dz <= ATTACK_REACH * ATTACK_REACH
            }
            // El dragón y los cristales no son `Mob`. El alcance fino lo mide la pelea.
            (None, None) => end_target,
        };
        if !in_reach {
            return Ok(());
        }
        let in_water = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .body_in_water(feet.0, feet.1, feet.2);
        let held = self.inventory.held();
        let mut enchant_bonus = enchantments::sharpness_bonus(held.enchantment_level("sharpness"));
        if let Some(mob) = mob.as_ref() {
            if mob.kind.sensitive_to_smite() {
                enchant_bonus += enchantments::species_bonus(held.enchantment_level("smite"));
            }
            if mob.kind.sensitive_to_bane() {
                enchant_bonus += enchantments::species_bonus(held.enchantment_level("bane_of_arthropods"));
            }
            if mob.kind.sensitive_to_impaling() {
                enchant_bonus += enchantments::species_bonus(held.enchantment_level("impaling"));
            }
        }
        if weapon.class == WeaponClass::Mace {
            enchant_bonus += enchantments::density_bonus(held.enchantment_level("density"), self.fall_distance);
        }
        let attacker = Attacker {
            weapon,
            effect_bonus: self.combat.effects.attack_bonus(),
            enchant_bonus,
            strength,
            sprinting: self.combat.sprinting,
            on_ground: self.sent_on_ground,
            // `Player.canCriticalAttack`: Ceguera impide los golpes críticos.
            falling: self.fall_distance > 0.0 && self.combat.effects.get(Effect::BLINDNESS).is_none(),
            in_water,
            horizontal_speed_sq: self.combat.horizontal_speed_sq,
        };
        let Some(outcome) = combat_rules::player_attack(&attacker) else {
            return Ok(());
        };
        if self.world.lock().unwrap_or_else(PoisonError::into_inner).end_contains(target_id) {
            let landed = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hit_end(target_id, eye, outcome.damage);
            let name = if landed {
                "minecraft:entity.player.attack.strong"
            } else {
                "minecraft:entity.player.attack.nodamage"
            };
            return self.sound_here(name, SoundSource::Players, 1.0);
        }
        let push_power = f64::from(outcome.knockback_bonus)
            + enchantments::knockback_power(held.enchantment_level("knockback"));
        let push = (push_power > 0.0).then(|| (push_power, combat_rules::facing_push(self.sent_yaw)));
        let ignite = enchantments::fire_aspect_ticks(held.enchantment_level("fire_aspect"));
        let breach = enchantments::breach_amount(held.enchantment_level("breach"));
        let sweep_ratio = enchantments::sweeping_ratio(held.enchantment_level("sweeping_edge"));
        let landed = if let Some(mob) = mob {
            let Some(amount) = self.damage_event(mob.entity_id, Some(self.entity_id), outcome.damage) else {
                return self.sound_here("minecraft:entity.player.attack.nodamage", SoundSource::Players, 1.0);
            };
            let mut hit = MobHit::new(amount, DamageKind::PlayerAttack);
            hit.player = Some(self.entity_id);
            hit.source = Some(feet);
            hit.extra_push = push;
            hit.ignite_ticks = ignite;
            let hurt = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hurt_mob(mob.entity_id, hit);
            match hurt {
                Some(hurt) if hurt.dealt > 0.0 || hurt.full => {
                    self.announce_mob_hurt(&hurt, DamageKind::PlayerAttack, Some(self.entity_id))?;
                    if outcome.sweep {
                        self.sweep_around(&mob, outcome.damage, sweep_ratio)?;
                    }
                    if hurt.dealt > 2.0 {
                        let center = hurt.mob.center();
                        self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::Particles {
                            particle: combat_packets::PARTICLE_DAMAGE_INDICATOR,
                            position: center,
                            spread: (0.1, 0.0, 0.1),
                            speed: 0.2,
                            count: (hurt.dealt * 0.5) as i32,
                        }))?;
                    }
                    true
                }
                _ => false,
            }
        } else if let Some(other) = player {
            let pvp = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .game_rules()
                .bool("pvp");
            if pvp && self.entities.is_vulnerable(other.entity_id) {
                let Some(amount) = self.damage_event(other.entity_id, Some(self.entity_id), outcome.damage) else {
                    return self.sound_here("minecraft:entity.player.attack.nodamage", SoundSource::Players, 1.0);
                };
                let mut damage = PlayerDamage::new(
                    amount,
                    format!("{} fue asesinado por {}", other.name, self.player_name),
                )
                .with_kind(DamageKind::PlayerAttack);
                damage.attacker = Some(self.entity_id);
                damage.source = Some(feet);
                damage.extra_push = push;
                damage.disables_shield_seconds = weapon.disables_shield_seconds;
                damage.breach = breach;
                damage.ignite_ticks = ignite;
                self.entities.enqueue_damage(other.entity_id, damage);
                true
            } else {
                false
            }
        } else {
            false
        };
        if !landed {
            return self.sound_here("minecraft:entity.player.attack.nodamage", SoundSource::Players, 1.0);
        }
        if outcome.knockback_bonus > 0.0 {
            self.sound_here("minecraft:entity.player.attack.knockback", SoundSource::Players, 1.0)?;
            self.combat.sprinting = false;
        }
        if outcome.critical {
            self.sound_here("minecraft:entity.player.attack.crit", SoundSource::Players, 1.0)?;
            self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::Animate {
                entity_id: target_id,
                action: 1,
            }))?;
        } else if outcome.sweep {
            self.sound_here("minecraft:entity.player.attack.sweep", SoundSource::Players, 1.0)?;
        } else {
            let name = if outcome.full_strength {
                "minecraft:entity.player.attack.strong"
            } else {
                "minecraft:entity.player.attack.weak"
            };
            self.sound_here(name, SoundSource::Players, 1.0)?;
        }
        if enchant_bonus > 0.0 {
            // `ClientboundAnimatePacket.MAGIC_CRITICAL_HIT` (= 2 en 26.3).
            self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::Animate {
                entity_id: target_id,
                action: 2,
            }))?;
        }
        if !self.creative && weapon.wear_per_attack > 0 {
            let slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
            self.wear_slot(slot, weapon.wear_per_attack, combat_packets::EVENT_MAINHAND_BREAK)?;
        }
        self.note_exhaustion(0.1)
    }

    /// `Player.doSweepAttack`: las criaturas junto al golpeado reciben el barrido y un empujón.
    fn sweep_around(&mut self, target: &Mob, attack_damage: f32, ratio: f32) -> Result<(), SessionError> {
        let Some(feet) = self.feet() else {
            return Ok(());
        };
        let push = combat_rules::facing_push(self.sent_yaw);
        let around: Vec<Mob> = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world
                .mobs_near(target.center(), 1.0)
                .into_iter()
                .filter(|mob| mob.entity_id != target.entity_id && mob.within(feet, 3.0))
                .collect()
        };
        for mob in around {
            let Some(amount) = self.damage_event(
                mob.entity_id,
                Some(self.entity_id),
                combat_rules::sweep_damage(attack_damage, ratio),
            )
            else {
                continue;
            };
            let mut hit = MobHit::new(amount, DamageKind::PlayerAttack);
            hit.player = Some(self.entity_id);
            hit.extra_push = Some((combat_rules::BASE_KNOCKBACK, push));
            let hurt = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hurt_mob(mob.entity_id, hit);
            if let Some(hurt) = hurt {
                self.announce_mob_hurt(&hurt, DamageKind::PlayerAttack, Some(self.entity_id))?;
            }
        }
        let yaw = f64::from(self.sent_yaw).to_radians();
        self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::Particles {
            particle: combat_packets::PARTICLE_SWEEP_ATTACK,
            position: (feet.0 - yaw.sin(), feet.1 + 0.9, feet.2 + yaw.cos()),
            spread: (0.0, 0.0, 0.0),
            speed: 0.0,
            count: 1,
        }))
    }

    /// Avisa de una criatura herida: evento de daño (el cliente pone el sonido y la
    /// animación) y su nueva velocidad.
    fn announce_mob_hurt(&mut self, hurt: &MobHurt, kind: DamageKind, cause: Option<i32>) -> Result<(), SessionError> {
        if hurt.teleported {
            self.broadcast_packet(&mobs::sync_packet(&hurt.mob))?;
            if let Some(data) = mobs::data_packet(&hurt.mob) {
                self.broadcast_packet(&data)?;
            }
            let sound = if hurt.mob.kind == MobKind::Shulker {
                "minecraft:entity.shulker.teleport"
            } else {
                "minecraft:entity.enderman.teleport"
            };
            self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::EntitySound {
                name: sound,
                source: SoundSource::Hostile,
                entity_id: hurt.mob.entity_id,
                volume: 1.0,
                pitch: 1.0,
                seed: 0,
            }))?;
        }
        if !hurt.full {
            return Ok(());
        }
        let damage_type = self.damage_type_id(kind);
        self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::DamageEvent {
            entity_id: hurt.mob.entity_id,
            damage_type,
            cause_id: cause,
            direct_id: cause,
            position: None,
        }))?;
        self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::Motion {
            entity_id: hurt.mob.entity_id,
            velocity: hurt.mob.velocity,
        }))
    }

    /// Índice del tipo de daño en el registro sincronizado (orden alfabético del data pack).
    fn damage_type_id(&self, kind: DamageKind) -> i32 {
        self.registry_index("minecraft:damage_type", kind.registry_name())
            .unwrap_or(0)
    }

    /// Clic derecho sobre una entidad: sacar un marco de objetos o dar de comer para criar.
    fn interact_entity(&mut self, entity_id: i32, hand: i32) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        let popped_frame = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take_item_frame(entity_id);
        if let Some(frame) = popped_frame {
            self.broadcast_packet(&ClientboundPacket::RemoveEntities {
                ids: vec![frame.entity_id],
            })?;
            return self.spawn_drop(frame.position, frame.item);
        }
        let menu_slot = if hand == 1 {
            inventory::OFFHAND_MENU_SLOT
        } else {
            inventory::HOTBAR_MENU_START + self.inventory.selected()
        };
        let stack = self.inventory.slot(menu_slot);
        if stack.is_empty() {
            return Ok(());
        }
        let fed = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .feed_mob(entity_id, stack.item_id);
        let Some((mob, loved)) = fed else {
            return Ok(());
        };
        if !self.creative {
            self.consume_slot(menu_slot)?;
        }
        if loved {
            self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::EntityEvent {
                entity_id: mob.entity_id,
                event: combat_packets::EVENT_LOVE_HEARTS,
            }))?;
        }
        Ok(())
    }

    // ---------- Daño recibido ----------

    /// `Player.hurtServer` para el daño que llega al buzón del jugador.
    fn receive_damage(&mut self, damage: PlayerDamage) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        if let Some(to) = damage.teleport {
            self.pearl_teleport(to)?;
        }
        if let Some(cell) = damage.gateway {
            self.cross_end_gateway(cell)?;
        }
        if self.creative && damage.kind != DamageKind::OutOfWorld {
            return Ok(());
        }
        if damage.kind.is_fire() && self.combat.effects.get(Effect::FIRE_RESISTANCE).is_some() {
            return Ok(());
        }
        let mut amount = damage.amount.max(0.0);
        if damage.from_mob {
            amount = mob_ai::scale_for_difficulty(amount, self.difficulty());
            if amount <= 0.0 {
                return Ok(());
            }
        }
        let feet = self.feet().unwrap_or((self.sent_x, self.sent_y, self.sent_z));
        // El escudo alzado para el golpe que llega de frente.
        if !damage.kind.bypasses_shield() && self.shield_raised() && amount > 0.0 {
            let blocked = shield::blocked_damage(amount, self.sent_yaw, feet, damage.source);
            if blocked > 0.0 {
                self.shield_blocked(blocked, damage.disables_shield_seconds)?;
                amount -= blocked;
                if amount <= 0.0 {
                    return Ok(());
                }
            }
        }
        if amount <= 0.0 && damage.kind != DamageKind::Thrown {
            return Ok(());
        }
        let Some(amount) = self.damage_event(self.entity_id, damage.attacker, amount) else {
            return Ok(());
        };
        let (mut dealt, full) = match self.combat.hurt.judge(amount) {
            HurtVerdict::Full(value) => (value, true),
            HurtVerdict::Partial(value) => (value, false),
            HurtVerdict::Ignored => return Ok(()),
        };
        if !damage.kind.bypasses_armor() {
            let pieces = [
                self.inventory.armor(0),
                self.inventory.armor(1),
                self.inventory.armor(2),
                self.inventory.armor(3),
            ];
            let mut totals = armor::totals(&pieces);
            totals.defense *= enchantments::armor_effectiveness(damage.breach);
            self.wear_armor(dealt)?;
            dealt = combat_rules::after_armor(dealt, &totals);
        }
        if damage.kind != DamageKind::OutOfWorld {
            dealt = enchantments::after_protection(dealt, self.protection_points(damage.kind));
        }
        if !damage.kind.bypasses_resistance() {
            dealt = combat_rules::after_resistance(dealt, self.combat.effects.amplifier(Effect::RESISTANCE));
        }
        let (dealt, absorption) = combat_rules::soak_absorption(dealt, self.combat.absorption);
        if absorption != self.combat.absorption {
            self.combat.absorption = absorption;
            self.send_absorption()?;
        }
        self.vitals.health = (self.vitals.health - dealt).max(0.0);
        if matches!(
            damage.kind,
            DamageKind::PlayerAttack | DamageKind::MobAttack | DamageKind::Arrow | DamageKind::Thrown
        ) {
            if let Some(attacker) = damage.attacker {
                self.apply_thorns(attacker)?;
            }
        }
        if damage.ignite_ticks > 0 {
            self.breath.fire_ticks = self.breath.fire_ticks.max(damage.ignite_ticks);
        }
        if full && damage.levitation_ticks > 0 {
            self.give_effect(crate::domain::effects::EffectInstance::new(
                Effect::LEVITATION,
                damage.levitation_ticks,
                0,
            ))?;
        }
        if full {
            let damage_type = self.damage_type_id(damage.kind);
            self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::DamageEvent {
                entity_id: self.entity_id,
                damage_type,
                cause_id: damage.attacker,
                direct_id: damage.attacker,
                position: if damage.attacker.is_none() { damage.source } else { None },
            }))?;
            if !damage.kind.no_knockback() {
                self.knock_back(feet, &damage)?;
            }
        }
        self.note_exhaustion(0.1)?;
        if self.vitals.health <= 0.0 {
            self.die_with(damage.message)
        } else {
            self.send_health()
        }
    }
}
