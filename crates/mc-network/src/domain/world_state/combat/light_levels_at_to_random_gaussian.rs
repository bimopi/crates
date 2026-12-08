
impl WorldState {
    // ---------- Luz para la aparición ----------

    /// Luz del cielo y de bloques en una casilla. Con caché, la propagada; sin ella, la
    /// columna. `None` si el terreno de ese chunk no está cargado.
    pub fn light_levels_at(&mut self, position: BlockCoord) -> Option<(u8, u8)> {
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
        if !self.terrain.contains_key(&chunk) {
            return None;
        }
        // La misma regla que el tic de bloques: sin caché no se propaga el chunk entero.
        Some(self.light_at(position))
    }

    /// ¿Ve el cielo esta casilla? (Ningún bloque sólido encima en su columna.)
    pub fn sees_sky(&self, position: BlockCoord) -> bool {
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
        match self.terrain.get(&chunk) {
            Some(terrain) => {
                let column = terrain.column(position.x, position.z);
                position.y > column.sky_top
                    && (position.y..position.y + 24).all(|y| {
                        let state = self.block_state(BlockCoord::new(position.x, y, position.z));
                        state == BLOCK_STATE_AIR || fluid::is_fluid(state) || super::foliage::passes_through(state)
                    })
            }
            None => false,
        }
    }

    // ---------- Criaturas golpeadas ----------

    /// Una criatura viva por su id.
    pub fn mob(&self, entity_id: i32) -> Option<Mob> {
        self.mobs
            .iter()
            .find(|mob| mob.entity_id == entity_id && mob.is_alive())
            .copied()
    }

    /// Criaturas vivas cuyo cuerpo está a menos de `reach` del punto.
    pub fn mobs_near(&self, at: (f64, f64, f64), reach: f64) -> Vec<Mob> {
        self.mobs
            .iter()
            .filter(|mob| mob.is_alive() && mob.within(at, reach))
            .copied()
            .collect()
    }

    /// `LivingEntity.hurtServer` para una criatura: invulnerabilidad, armadura, enfado o
    /// pánico, empuje y muerte. `None` si no existe o ya está muriendo.
    pub fn hurt_mob(&mut self, entity_id: i32, hit: MobHit) -> Option<MobHurt> {
        let index = self
            .mobs
            .iter()
            .position(|mob| mob.entity_id == entity_id && mob.is_alive())?;
        let mut mob = self.mobs[index];
        if mob.kind == MobKind::Enderman && hit.kind.is_projectile() {
            // Los enderman no se dejan tocar por proyectiles: se van a otra parte.
            let teleported = self.teleport_randomly(&mut mob);
            self.mobs[index] = mob;
            return Some(MobHurt {
                mob,
                full: false,
                dealt: 0.0,
                died: false,
                teleported,
            });
        }
        if mob.kind == MobKind::Shulker && mob.shulker_peek == 0 && hit.kind == DamageKind::Arrow {
            return Some(MobHurt {
                mob,
                full: false,
                dealt: 0.0,
                died: false,
                teleported: false,
            });
        }
        let stats = mob.kind.stats();
        let mut damage = hit.damage.max(0.0);
        let armor = if mob.kind == MobKind::Shulker && mob.shulker_peek == 0 {
            stats.armor + 20.0
        } else {
            stats.armor
        };
        if !hit.kind.bypasses_armor() && armor > 0.0 {
            damage = combat_rules::after_armor(
                damage,
                &super::combat::armor::ArmorTotals {
                    defense: armor,
                    toughness: 0.0,
                    knockback_resistance: 0.0,
                },
            );
        }
        let (dealt, full) = match mob.hurt.judge(damage) {
            HurtVerdict::Full(amount) => (amount, true),
            HurtVerdict::Partial(amount) => (amount, false),
            HurtVerdict::Ignored => {
                return Some(MobHurt {
                    mob,
                    full: false,
                    dealt: 0.0,
                    died: false,
                    teleported: false,
                })
            }
        };
        if hit.ignite_ticks > 0 {
            mob.fire_ticks = mob.fire_ticks.max(hit.ignite_ticks);
        }
        mob.health -= dealt;
        if let Some(player) = hit.player {
            mob.blame = Some(Blame {
                player,
                ticks: mobs::PLAYER_MEMORY_TICKS,
            });
            match stats.temper {
                Temper::Passive => mob.panic_ticks = mobs::PANIC_TICKS,
                Temper::Neutral | Temper::Hostile => {
                    mob.provoked_by = Some(player);
                    mob.target = Some(player);
                }
            }
        } else if stats.temper == Temper::Passive && dealt > 0.0 {
            mob.panic_ticks = mobs::PANIC_TICKS;
        }
        let mut pushed = false;
        if full && !hit.kind.no_knockback() {
            let (xd, zd) = match hit.source {
                Some((sx, _, sz)) => (sx - mob.x, sz - mob.z),
                None => (0.0, 0.0),
            };
            mob.velocity = combat_rules::knockback(
                mob.velocity,
                mob.on_ground,
                combat_rules::BASE_KNOCKBACK,
                xd,
                zd,
                0.0,
            );
            pushed = true;
        }
        if let Some((power, (px, pz))) = hit.extra_push {
            mob.velocity = combat_rules::knockback(mob.velocity, mob.on_ground, power, px, pz, 0.0);
            pushed = true;
        }
        if pushed {
            mob.on_ground = false;
        }
        let died = mob.health <= 0.0;
        if died {
            mob.health = 0.0;
            mob.dying = Some(0);
            mob.velocity = (0.0, mob.velocity.1, 0.0);
            if mob.persistent {
                self.dirty = true;
            }
            let killer = mob.blame.map(|blame| blame.player);
            self.combat.pending_deaths.push(MobDeath { mob, killer });
        }
        let mut teleported = false;
        if !died
            && mob.kind == MobKind::Shulker
            && (mob.shulker_peek == 0
                || (mob.health < stats.max_health * 0.5 && self.random_unit() < 0.25))
        {
            teleported = self.teleport_shulker(&mut mob);
        }
        self.mobs[index] = mob;
        Some(MobHurt {
            mob,
            full,
            dealt,
            died,
            teleported,
        })
    }

    /// ¿Puede un shulker quedarse anclado en `pos` pegado a la cara `face` (0..=5)?
    pub(crate) fn shulker_can_stay(&self, pos: BlockCoord, face: u8) -> bool {
        if !is_in_world(pos.y) || self.blocks_movement(pos) {
            return false;
        }
        const FACES: [(i32, i32, i32); 6] = [
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
            (-1, 0, 0),
            (1, 0, 0),
        ];
        let support = pos.offset(FACES[usize::from(face.min(5))]);
        let state = self.block_state(support);
        state != BLOCK_STATE_AIR
            && !super::block_state::is(state, "bedrock")
            && self.blocks_movement(support)
    }

    /// `Shulker.teleportSomewhere`: hasta 5 intentos en 17×17×17 buscando pared o suelo libre.
    pub(crate) fn teleport_shulker(&mut self, mob: &mut Mob) -> bool {
        let cur = BlockCoord::new(mob.x.floor() as i32, mob.y.floor() as i32, mob.z.floor() as i32);
        for _ in 0..5 {
            let candidate = BlockCoord::new(
                cur.x + self.random_index(17) as i32 - 8,
                cur.y + self.random_index(17) as i32 - 8,
                cur.z + self.random_index(17) as i32 - 8,
            );
            if candidate == cur || !is_in_world(candidate.y) {
                continue;
            }
            for face in 0..6u8 {
                if self.shulker_can_stay(candidate, face) {
                    mob.x = f64::from(candidate.x) + 0.5;
                    mob.y = f64::from(candidate.y);
                    mob.z = f64::from(candidate.z) + 0.5;
                    mob.velocity = (0.0, 0.0, 0.0);
                    mob.shulker_face = face;
                    mob.shulker_peek = 0;
                    return true;
                }
            }
        }
        false
    }

    /// `EnderMan.teleport`: busca suelo libre a menos de 32 bloques (16 intentos).
    fn teleport_randomly(&mut self, mob: &mut Mob) -> bool {
        for _ in 0..16 {
            let x = mob.x + (self.random_unit() - 0.5) * 64.0;
            let z = mob.z + (self.random_unit() - 0.5) * 64.0;
            let y = mob.y + ((self.random_unit() * 64.0) as i32 - 32) as f64;
            if let Some(floor) = self.floor_near(x.floor() as i32, y.floor() as i32, z.floor() as i32, 3) {
                mob.x = x.floor() + 0.5;
                mob.y = f64::from(floor);
                mob.z = z.floor() + 0.5;
                mob.velocity = (0.0, 0.0, 0.0);
                return true;
            }
        }
        false
    }

    /// Una casilla con aire para un cuerpo de 3 de alto y suelo sólido debajo, buscando
    /// hacia abajo desde `y` como mucho `depth` bloques.
    fn floor_near(&self, x: i32, y: i32, z: i32, depth: i32) -> Option<i32> {
        let chunk = (x.div_euclid(16), z.div_euclid(16));
        if !self.terrain.contains_key(&chunk) {
            return None;
        }
        for feet in (y - depth..=y).rev() {
            let at = |dy: i32| BlockCoord::new(x, feet + dy, z);
            if self.blocks_movement(at(-1))
                && !self.blocks_movement(at(0))
                && !self.blocks_movement(at(1))
                && !self.blocks_movement(at(2))
                && !fluid::is_fluid(self.block_state(at(0)))
            {
                return Some(feet);
            }
        }
        None
    }

    /// Saca las muertes pendientes para anunciarlas y repartir el botín.
    pub(crate) fn take_pending_deaths(&mut self) -> Vec<MobDeath> {
        std::mem::take(&mut self.combat.pending_deaths)
    }

    // ---------- Proyectiles ----------

    /// Golpea una bala guiada de shulker en vuelo (`ShulkerBullet.hurtServer`): la destruye al instante.
    pub fn hit_shulker_bullet(
        &mut self,
        entity_id: i32,
        eye: (f64, f64, f64),
        reach: f64,
    ) -> Option<(f64, f64, f64)> {
        let idx = self.combat.projectiles.iter().position(|p| {
            p.entity_id == entity_id
                && p.kind == ProjectileKind::ShulkerBullet
                && {
                    let dx = p.x - eye.0;
                    let dy = p.y - eye.1;
                    let dz = p.z - eye.2;
                    dx * dx + dy * dy + dz * dz <= reach * reach
                }
        })?;
        let bullet = self.combat.projectiles.swap_remove(idx);
        Some(bullet.position())
    }

    pub fn spawn_projectile(&mut self, projectile: Projectile) {
        self.combat.projectiles.push(projectile);
    }

    pub fn spawn_attached_firework(&mut self, firework: projectiles::AttachedFirework) {
        self.combat.fireworks.push(firework);
    }

    pub fn projectiles(&self) -> &[Projectile] {
        &self.combat.projectiles
    }

    /// Avanza un tic los proyectiles: vuelan, se clavan o tocan a un jugador o criatura.
    /// `players` son los jugadores a los que pueden dar (los vulnerables).
    pub fn step_projectiles(&mut self, players: &[MobTarget], mut allocate: impl FnMut() -> i32) -> ProjectileEvents {
        let mut events = ProjectileEvents::default();
        let mut fireworks = std::mem::take(&mut self.combat.fireworks);
        fireworks.retain_mut(|fw| {
            if fw.remaining_ticks <= 1 {
                events.firework_explosions.push(fw.entity_id);
                events.removed.push(fw.entity_id);
                false
            } else {
                fw.remaining_ticks -= 1;
                true
            }
        });
        self.combat.fireworks = fireworks;
        let mut kept = Vec::with_capacity(self.combat.projectiles.len());
        for mut projectile in std::mem::take(&mut self.combat.projectiles) {
            let shooter = projectile.shooter.entity_id();
            let young = projectile.age < 5;
            let kind = projectile.kind;
            let bullet_target_pos = if kind == ProjectileKind::ShulkerBullet {
                projectile.bullet_target.and_then(|target_id| {
                    players
                        .iter()
                        .find(|p| p.entity_id == target_id && p.vulnerable && !p.y.is_nan())
                        .map(|p| (p.x, p.y + 0.9, p.z))
                })
            } else {
                None
            };
            let impact = {
                let mobs = &self.mobs;
                let in_end = self.dimension == Dimension::End;
                let find_entity = |at: (f64, f64, f64)| {
                    let skip = |id: i32| young && Some(id) == shooter;
                    if let Some(player) = players.iter().find(|player| {
                        player.vulnerable
                            && !skip(player.entity_id)
                            && !player.y.is_nan()
                            && (at.0 - player.x).abs() <= 0.3 + 0.15
                            && (at.2 - player.z).abs() <= 0.3 + 0.15
                            && at.1 >= player.y - 0.15
                            && at.1 <= player.y + 1.8 + 0.15
                    }) {
                        return Some(player.entity_id);
                    }
                    if let Some(crystal) = self.end.crystal_at(at.0, at.1, at.2) {
                        if !skip(crystal) {
                            return Some(crystal);
                        }
                    }
                    if let Some(dragon) = self.end.dragon_at(at.0, at.1, at.2) {
                        if !skip(dragon) {
                            return Some(dragon);
                        }
                    }
                    mobs.iter()
                        .find(|mob| {
                            mob.is_alive()
                                && !skip(mob.entity_id)
                                && mob.within(at, 0.15)
                        })
                        .map(|mob| mob.entity_id)
                };
                if kind == ProjectileKind::ShulkerBullet {
                    projectiles::step_bullet(
                        &mut projectile,
                        bullet_target_pos,
                        |cell| self.blocks_movement(cell),
                        find_entity,
                    )
                } else {
                    projectiles::step_with_gateway(
                        &mut projectile,
                        |cell| self.blocks_movement(cell),
                        |cell| in_end && super::block_state::is(self.block_state(cell), "end_gateway"),
                        find_entity,
                    )
                }
            };
            match impact {
                Impact::None => {
                    let lifetime = if projectile.in_ground {
                        projectiles::ARROW_GROUND_LIFE
                    } else {
                        projectiles::MAX_FLIGHT_TICKS
                    };
                    if projectile.age > lifetime || projectile.y < f64::from(MIN_Y - 64) {
                        events.removed.push(projectile.entity_id);
                    } else {
                        if !projectile.in_ground {
                            events.moved.push(projectile);
                        }
                        kept.push(projectile);
                    }
                }
                Impact::Block(at) => {
                    if let Some(hit_cell) = projectile.hit_block {
                        let hit_state = self.block_state(hit_cell);
                        if super::block_state::is(hit_state, "chorus_flower")
                            && self.set_block_state(hit_cell, BLOCK_STATE_AIR)
                        {
                            events.broken_blocks.push((hit_cell, hit_state));
                            if projectile.kind == ProjectileKind::Arrow {
                                events.moved.push(projectile);
                                kept.push(projectile);
                                continue;
                            }
                            self.land_throwable(
                                projectile.kind,
                                &projectile,
                                at,
                                &mut events,
                                &mut allocate,
                            );
                            events.removed.push(projectile.entity_id);
                            continue;
                        }
                    }
                    match projectile.kind {
                        ProjectileKind::Arrow => {
                            projectile.in_ground = true;
                            projectile.velocity = (0.0, 0.0, 0.0);
                            projectile.age = 0;
                            events.stuck.push(projectile);
                            kept.push(projectile);
                        }
                        kind => {
                            self.land_throwable(kind, &projectile, at, &mut events, &mut allocate);
                            events.removed.push(projectile.entity_id);
                        }
                    }
                }
                Impact::Entity(target, at) => {
                    let roll = self.random_unit();
                    let mut damage = match projectile.kind {
                        ProjectileKind::Arrow => projectile.arrow_damage(roll),
                        ProjectileKind::ShulkerBullet => 4.0,
                        _ => 0.0,
                    };
                    damage += projectile.enchant_damage;
                    if self.end_contains(target) {
                        // Flechas y proyectiles dañan al dragón con su daño real (o rompen el cristal).
                        let hit_damage = if projectile.kind == ProjectileKind::Arrow {
                            damage
                        } else {
                            1.0
                        };
                        let _ = self.hit_end_projectile(
                            target,
                            at,
                            hit_damage,
                            projectile.kind == ProjectileKind::Arrow,
                        );
                        events.removed.push(projectile.entity_id);
                        continue;
                    }
                    let kind = match projectile.kind {
                        ProjectileKind::Arrow => DamageKind::Arrow,
                        _ => DamageKind::Thrown,
                    };
                    if players.iter().any(|player| player.entity_id == target) {
                        events.player_hits.push(PlayerHit {
                            player: target,
                            projectile,
                            damage,
                        });
                    } else {
                        let mut hit = MobHit::new(damage, kind);
                        if let Shooter::Player(id) = projectile.shooter {
                            hit.player = Some(id);
                        }
                        hit.source = Some((at.0 - projectile.velocity.0, at.1, at.2 - projectile.velocity.2));
                        if projectile.punch > 0 {
                            let (vx, _, vz) = projectile.velocity;
                            hit.extra_push = Some((
                                super::combat::enchantments::knockback_power(projectile.punch),
                                (-vx, -vz),
                            ));
                        }
                        hit.ignite_ticks = projectile.ignite_ticks;
                        let target_before = self.mob(target);
                        if let Some(mut hurt) = self.hurt_mob(target, hit) {
                            // `Shulker.hitByShulkerBullet`: si estaba abierto y no teletransportó por poca vida,
                            // teletransporta y puede dejar otro shulker en su sitio (salvo mucha densidad).
                            if projectile.kind == ProjectileKind::ShulkerBullet
                                && !hurt.died
                                && !hurt.teleported
                                && target_before.is_some_and(|m| m.kind == MobKind::Shulker && m.shulker_peek != 0)
                            {
                                if let Some(old_pos) = target_before.map(|m| (m.x, m.y, m.z)) {
                                    let mut moved_mob = hurt.mob;
                                    if self.teleport_shulker(&mut moved_mob) {
                                        if let Some(slot) = self.mobs.iter_mut().find(|m| m.entity_id == moved_mob.entity_id) {
                                            *slot = moved_mob;
                                        }
                                        hurt.mob = moved_mob;
                                        hurt.teleported = true;
                                        let nearby = self
                                            .mobs
                                            .iter()
                                            .filter(|m| {
                                                m.is_alive()
                                                    && m.kind == MobKind::Shulker
                                                    && m.entity_id != moved_mob.entity_id
                                                    && (m.x - old_pos.0).abs() <= 8.5
                                                    && (m.y - old_pos.1).abs() <= 8.5
                                                    && (m.z - old_pos.2).abs() <= 8.5
                                            })
                                            .count();
                                        if self.random_unit() >= (nearby as f64) / 5.0 {
                                            let old_cell = BlockCoord::new(
                                                old_pos.0.floor() as i32,
                                                old_pos.1.floor() as i32,
                                                old_pos.2.floor() as i32,
                                            );
                                            let baby = self.summon_city_shulker(old_cell, allocate());
                                            events.spawned_mobs.push(baby);
                                        }
                                    }
                                }
                            }
                            events.mob_hits.push(hurt);
                        }
                    }
                    if projectile.kind != ProjectileKind::Arrow {
                        self.land_throwable(projectile.kind, &projectile, at, &mut events, &mut allocate);
                    }
                    events.removed.push(projectile.entity_id);
                }
                Impact::Gateway(cell) => {
                    if let Shooter::Player(owner) = projectile.shooter {
                        events.pearl_gateways.push((owner, cell));
                    }
                    events.removed.push(projectile.entity_id);
                }
            }
        }
        self.combat.projectiles = kept;
        events
    }

    /// Lo que hace al romperse una bola de nieve, un huevo o una perla.
    fn land_throwable(
        &mut self,
        kind: ProjectileKind,
        projectile: &Projectile,
        at: (f64, f64, f64),
        events: &mut ProjectileEvents,
        allocate: &mut impl FnMut() -> i32,
    ) {
        match kind {
            ProjectileKind::EnderPearl => {
                if let Shooter::Player(owner) = projectile.shooter {
                    events.pearls.push((owner, at));
                }
                if self.random_unit() < 0.05 {
                    let mite = Mob::new(allocate(), MobKind::Endermite, at.0, at.1, at.2);
                    self.mobs.push(mite);
                    events.spawned_mobs.push(mite);
                }
            }
            ProjectileKind::Egg => {
                // `ThrownEgg.onHit`: 1/8 sale un pollito, y de esos 1/32 salen cuatro.
                if self.random_unit() < 1.0 / 8.0 {
                    let count = if self.random_unit() < 1.0 / 32.0 { 4 } else { 1 };
                    for _ in 0..count {
                        let mut chick = Mob::new(allocate(), MobKind::Chicken, at.0, at.1.floor(), at.2);
                        chick.age = mobs::BABY_AGE;
                        chick.persistent = true;
                        self.mobs.push(chick);
                        events.chicks.push(chick);
                    }
                }
                events.shattered.push((projectile.entity_id, at));
            }
            _ => events.shattered.push((projectile.entity_id, at)),
        }
    }

    /// Flechas clavadas que se pueden recoger junto a los pies del jugador; se quitan.
    pub fn take_arrows_near(&mut self, feet: (f64, f64, f64)) -> Vec<i32> {
        let mut taken = Vec::new();
        self.combat.projectiles.retain(|projectile| {
            let close = projectile.in_ground
                && projectile.pickup
                && (projectile.x - feet.0).abs() <= 1.3
                && (projectile.z - feet.2).abs() <= 1.3
                && projectile.y >= feet.1 - 0.5
                && projectile.y <= feet.1 + 2.3;
            if close {
                taken.push(projectile.entity_id);
            }
            !close
        });
        taken
    }

    // ---------- Orbes de experiencia ----------

    /// Reparte `amount` puntos en orbes en ese punto (`ExperienceOrb.award`).
    pub fn award_experience(
        &mut self,
        at: (f64, f64, f64),
        amount: i32,
        mut allocate: impl FnMut() -> i32,
    ) -> Vec<ExperienceOrb> {
        let mut out = Vec::new();
        for value in xp::split_into_orbs(amount) {
            let mut orb = ExperienceOrb::new(allocate(), value, at.0, at.1, at.2);
            orb.vx = (self.random_unit() * 0.2 - 0.1) * 2.0;
            orb.vz = (self.random_unit() * 0.2 - 0.1) * 2.0;
            self.combat.orbs.push(orb);
            out.push(orb);
        }
        out
    }

    pub fn orbs(&self) -> &[ExperienceOrb] {
        &self.combat.orbs
    }

    /// Avanza un tic los orbes hacia el jugador más cercano. Los que caducan se quitan.
    pub fn step_orbs(&mut self, players: &[MobTarget]) -> OrbEvents {
        let mut events = OrbEvents::default();
        let mut orbs = std::mem::take(&mut self.combat.orbs);
        orbs.retain_mut(|orb| {
            let nearest = players
                .iter()
                .filter(|player| player.vulnerable && !player.y.is_nan())
                .map(|player| player.position())
                .min_by(|a, b| {
                    let da = (a.0 - orb.x).powi(2) + (a.1 - orb.y).powi(2) + (a.2 - orb.z).powi(2);
                    let db = (b.0 - orb.x).powi(2) + (b.1 - orb.y).powi(2) + (b.2 - orb.z).powi(2);
                    da.total_cmp(&db)
                });
            let (fx, fy, fz) = (orb.x.floor() as i32, orb.y.floor() as i32, orb.z.floor() as i32);
            let floor = (0..3)
                .map(|down| fy - down)
                .find(|y| self.blocks_movement(BlockCoord::new(fx, *y, fz)))
                .map(|y| f64::from(y + 1));
            let before = (orb.x, orb.y, orb.z);
            orb.step(nearest, floor);
            if orb.age > xp::ORB_LIFETIME_TICKS || orb.y < f64::from(MIN_Y - 64) {
                events.removed.push(orb.entity_id);
                return false;
            }
            if (orb.x, orb.y, orb.z) != before {
                events.moved.push(*orb);
            }
            true
        });
        self.combat.orbs = orbs;
        events
    }

    /// Orbes que toca el jugador: se quitan y se devuelven para sumar su valor.
    pub fn take_orbs_touching(&mut self, feet: (f64, f64, f64), limit: usize) -> Vec<ExperienceOrb> {
        let mut taken = Vec::new();
        self.combat.orbs.retain(|orb| {
            if taken.len() < limit && orb.touches(feet) {
                taken.push(*orb);
                false
            } else {
                true
            }
        });
        taken
    }

    /// Entero al azar en `0..len` del generador del mundo (para el botín y la experiencia).
    pub(crate) fn roll(&mut self, len: usize) -> usize {
        self.random_index(len.max(1))
    }

    /// Normal estándar para la desviación de los disparos (Box-Muller sobre el xorshift).
    pub(crate) fn random_gaussian(&mut self) -> f64 {
        let u1 = self.random_unit().max(1e-12);
        let u2 = self.random_unit();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
}
