// Combate del jugador: golpes a criaturas y a otros jugadores, daño recibido con escudo,
// armadura, efectos y empuje, experiencia, pociones, arco y objetos arrojadizos.
// Es otro `impl Session` del mismo módulo (ver `mod.rs`).

use crate::domain::combat::armor;
use crate::domain::combat::damage::DamageKind;
use crate::domain::combat::durability;
use crate::domain::combat::packets::{self as combat_packets, CombatAction, CombatPacket, DataValue, SoundSource};
use crate::domain::combat::rules::{self as combat_rules, Attacker, HurtCooldown, HurtVerdict};
use crate::domain::combat::shield;
use crate::domain::combat::enchantments::{self, ArmorEnchants};
use crate::domain::combat::weapons::{self, WeaponClass, WeaponStats};
use crate::domain::effects::{self, ActiveEffects, Effect, EffectInstance};
use crate::domain::experience::{self as xp, Experience};
use crate::domain::food_effects;
use crate::domain::mobs::ai as mob_ai;
use crate::domain::projectiles::{self, Projectile, ProjectileKind, Shooter};
use crate::domain::mobs::Mob;
use crate::domain::world_state::{MobHit, MobHurt};
use crate::ports::PlayerDamage;

/// Alcance máximo para pegar: 3 bloques de vanilla y 3 de tolerancia (`isWithinAttackRange`).
const ATTACK_REACH: f64 = 6.0;
/// Índices de datos sincronizados del jugador: banderas de uso y absorción.
const DATA_LIVING_FLAGS: u8 = 8;
const DATA_PLAYER_ABSORPTION: u8 = 17;

/// Lo que el jugador tiene en uso con el clic derecho mantenido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UseKind {
    Bow,
    Drink,
    Shield,
}

#[derive(Debug, Clone, Copy)]
struct ItemUse {
    kind: UseKind,
    menu_slot: usize,
    hand: i32,
    item_id: i32,
    started: Instant,
}

/// Estado de combate de un jugador.
struct CombatState {
    /// Último reinicio de la barra de ataque (golpe, balanceo o cambio de objeto).
    attack_reset: Instant,
    sprinting: bool,
    effects: ActiveEffects,
    effect_clock: Instant,
    absorption: f32,
    hurt: HurtCooldown,
    hurt_clock: Instant,
    using: Option<ItemUse>,
    /// El escudo no sirve hasta entonces (lo desactivó un hacha).
    shield_ready_at: Option<Instant>,
    last_feet: Option<(f64, f64, f64)>,
    horizontal_speed_sq: f64,
    orb_clock: Instant,
    /// Lo último que se dijo al registro: ¿se le puede atacar?
    vulnerable: Option<bool>,
    /// Estado del dado de Irrompibilidad. Cero todavía no se ha sembrado.
    durability_rng: u64,
}

impl CombatState {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            attack_reset: now,
            sprinting: false,
            effects: ActiveEffects::default(),
            effect_clock: now,
            absorption: 0.0,
            hurt: HurtCooldown::default(),
            hurt_clock: now,
            using: None,
            shield_ready_at: None,
            last_feet: None,
            horizontal_speed_sq: 0.0,
            orb_clock: now,
            vulnerable: None,
            durability_rng: 0,
        }
    }
}

fn item_name(item_id: i32) -> &'static str {
    mc_registry::domain::item_registry::item_name(item_id).unwrap_or("")
}

fn item_id_of(name: &str) -> i32 {
    mc_registry::domain::item_registry::item_id(name).unwrap_or(-1)
}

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
        let weapon = self.held_weapon();
        let ticks = self.combat.attack_reset.elapsed().as_secs_f32() * 20.0;
        let strength = combat_rules::attack_strength(ticks, &weapon);
        self.combat.attack_reset = Instant::now();
        let (mob, player) = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            (world.mob(target_id), None::<PlayerSnapshot>)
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
            (None, None) => false,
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
            falling: self.fall_distance > 0.0,
            in_water,
            horizontal_speed_sq: self.combat.horizontal_speed_sq,
        };
        let Some(outcome) = combat_rules::player_attack(&attacker) else {
            return Ok(());
        };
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
            if self.entities.is_vulnerable(other.entity_id) {
                let mut damage = PlayerDamage::new(
                    outcome.damage,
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
            return self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::EntitySound {
                name: "minecraft:entity.enderman.teleport",
                source: SoundSource::Hostile,
                entity_id: hurt.mob.entity_id,
                volume: 1.0,
                pitch: 1.0,
                seed: 0,
            }));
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

    /// Clic derecho sobre una entidad: dar de comer a un animal para criar.
    fn interact_entity(&mut self, entity_id: i32, hand: i32) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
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

    /// Efectos de la comida que se acaba de comer (manzana de oro, carne podrida...).
    fn apply_food_effects(&mut self, item_id: i32) -> Result<(), SessionError> {
        for food in food_effects::food_effects(item_name(item_id)) {
            let roll = (self.entity_id as u64)
                .wrapping_mul(6364136223846793005)
                .wrapping_add(self.combat.attack_reset.elapsed().as_nanos() as u64);
            if food.chance >= 1.0 || ((roll >> 33) % 1000) as f32 / 1000.0 < food.chance {
                self.give_effect(food.effect)?;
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
        arrow.critical = power >= 1.0;
        arrow.pickup = !self.creative;
        arrow.enchant_damage = enchantments::power_bonus(bow.enchantment_level("power"));
        arrow.punch = bow.enchantment_level("punch");
        arrow.ignite_ticks = enchantments::flame_ticks(bow.enchantment_level("flame"));
        let saves_arrow = enchantments::infinity_saves_arrow(bow.enchantment_level("infinity"));
        self.launch(arrow)?;
        if !self.creative {
            if let Some(slot) = arrows {
                // `find_arrows` solo ve `minecraft:arrow`. Infinidad no gasta esa flecha.
                if !saves_arrow {
                    self.consume_slot(slot)?;
                }
            }
            let event = combat_packets::EVENT_MAINHAND_BREAK;
            self.wear_slot(bow_slot, 1, event)?;
        }
        self.sound_here(ProjectileKind::Arrow.throw_sound(), SoundSource::Players, 1.0 / 1.2 + power * 0.5)
    }

    /// Lanzar una bola de nieve, un huevo o una perla (`ThrowableItem`).
    fn throw(&mut self, kind: ProjectileKind, menu_slot: usize, yaw: f32, pitch: f32) -> Result<(), SessionError> {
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

    /// Reparación: la pieza con Reparación más gastada (empate: la primera de
    /// armadura, mano secundaria, barra e inventario). Vanilla elige al azar.
    /// Devuelve la experiencia que aún se convierte en niveles.
    fn mend_with_experience(&mut self, xp: i32) -> Result<i32, SessionError> {
        if xp <= 0 {
            return Ok(xp.max(0));
        }
        let mut order = Vec::with_capacity(41);
        order.extend(5..=8);
        order.push(inventory::OFFHAND_MENU_SLOT);
        order.extend(inventory::HOTBAR_MENU_START..inventory::HOTBAR_MENU_START + inventory::HOTBAR_SIZE);
        order.extend(inventory::MAIN_MENU_START..inventory::HOTBAR_MENU_START);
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

    /// Al morir: la experiencia cae en orbes, los efectos se van y sale la pantalla de muerte.
    fn on_combat_death(&mut self, message: &str) -> Result<(), SessionError> {
        self.combat.using = None;
        self.combat.sprinting = false;
        self.combat.absorption = 0.0;
        for effect in self.combat.effects.clear() {
            self.send(&ClientboundPacket::Combat(CombatPacket::RemoveEffect {
                entity_id: self.entity_id,
                effect: effect.0,
            }))?;
        }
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
        if let Some(item) = held_item {
            let wear = weapons::weapon_stats(item).wear_per_block;
            if wear > 0 && !instant {
                let slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
                self.wear_slot(slot, wear, combat_packets::EVENT_MAINHAND_BREAK)?;
            }
        }
        if harvested {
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

/// Paquete de un orbe de experiencia: su valor va en el campo de datos.
fn orb_packet(orb: &crate::domain::experience::ExperienceOrb) -> ClientboundPacket {
    ClientboundPacket::Combat(CombatPacket::Spawn {
        entity_id: orb.entity_id,
        uuid: Uuid::from_u128(0xE000_0000_0000_0000 | u128::from(orb.entity_id as u32)),
        entity_type: xp::ORB_ENTITY_TYPE,
        position: (orb.x, orb.y, orb.z),
        velocity: (orb.vx, orb.vy, orb.vz),
        yaw: 0.0,
        pitch: 0.0,
        data: orb.value,
    })
}

