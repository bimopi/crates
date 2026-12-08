use super::mobs::ai;
use super::mobs::path;
use super::combat::packets;
use super::ClientboundPacket;
use super::mobs::body::{self as mob_body, Body};
use super::mobs::spawning;
use super::survival;

impl WorldState {
    /// Criaturas vivas, en orden de aparición.
    pub fn mobs(&self) -> Vec<Mob> {
        self.mobs.clone()
    }

    /// Avanza un tic las criaturas viendo solo dónde están los jugadores en el plano:
    /// nadie es vulnerable, así que nadie es atacado. Lo usan las pruebas antiguas.
    pub fn step_mobs(&mut self, players: &[(f64, f64)], allocate: impl FnMut() -> i32) -> MobEvents {
        let targets: Vec<MobTarget> = players
            .iter()
            .map(|&(x, z)| MobTarget::bystander(x, z))
            .collect();
        self.step_creatures(&targets, allocate)
    }

    /// Un tic de criaturas: mueren, se van lejos de todos, aparecen (las pasivas en la
    /// hierba, los monstruos en la oscuridad), y cada una piensa y se mueve.
    pub fn step_creatures(&mut self, players: &[MobTarget], mut allocate: impl FnMut() -> i32) -> MobEvents {
        let started = Instant::now();
        let mut events = MobEvents::default();
        let time = self.time;
        let day = ai::is_day(time);
        let difficulty = self.difficulty;

        // Animación de muerte: a los 20 tics se quitan con una nube de humo.
        let mut kept = Vec::with_capacity(self.mobs.len());
        for mut mob in std::mem::take(&mut self.mobs) {
            if let Some(ticks) = mob.dying {
                if ticks + 1 >= mobs::DEATH_TICKS {
                    events.entity_events.push((mob.entity_id, packets::EVENT_POOF));
                    events.removed.push(mob.entity_id);
                    continue;
                }
                mob.dying = Some(ticks + 1);
                kept.push(mob);
                continue;
            }
            if mob.kind == MobKind::Endermite && !mob.persistent {
                mob.egg_ticks = mob.egg_ticks.saturating_sub(1);
                if mob.egg_ticks == 0 {
                    events.removed.push(mob.entity_id);
                    continue;
                }
            }
            let nearest = players
                .iter()
                .map(|player| {
                    let (dx, dz) = (mob.x - player.x, mob.z - player.z);
                    dx * dx + dz * dz
                })
                .fold(f64::INFINITY, f64::min);
            let far = nearest > mobs::DESPAWN_DISTANCE * mobs::DESPAWN_DISTANCE;
            let peaceful_monster = difficulty == 0 && mob.kind.is_monster();
            let random_leave = mob.kind.is_monster()
                && nearest > mobs::RANDOM_DESPAWN_DISTANCE * mobs::RANDOM_DESPAWN_DISTANCE
                && mob.target.is_none()
                && self.random_unit() < mobs::RANDOM_DESPAWN_CHANCE;
            if mob.persistent || !(far || peaceful_monster || random_leave) {
                kept.push(mob);
            } else {
                events.removed.push(mob.entity_id);
            }
        }
        self.mobs = kept;

        // Los pesos de aparición son los del overworld: el Nether y el End aún no tienen
        // los suyos, así que allí no aparece nada solo (lo invocado sí vive).
        let spawn_mobs = self.game_rules.bool("spawn_mobs");
        let spawn_monsters = self.game_rules.bool("spawn_monsters");
        if spawn_mobs {
            if self.dimension == super::dimensions::Dimension::Overworld {
                self.spawn_passive(players, &mut allocate, &mut events);
                if difficulty > 0 && spawn_monsters {
                    self.spawn_monster(players, &mut allocate, &mut events);
                }
            } else if self.dimension == super::dimensions::Dimension::End && difficulty > 0 && spawn_monsters {
                self.spawn_endermen(players, &mut allocate, &mut events);
            }
        }

        for index in 0..self.mobs.len() {
            let mut mob = self.mobs[index];
            if !mob.is_alive() {
                continue;
            }
            // Fuera de la distancia de simulación la criatura se queda quieta, como una
            // entidad de un chunk que vanilla no hace avanzar.
            if !self.is_simulated(BlockCoord::new(mob.x.floor() as i32, 0, mob.z.floor() as i32)) {
                continue;
            }
            let before = (mob.x, mob.y, mob.z, mob.yaw);
            self.think(&mut mob, players, day, difficulty, &mut allocate, &mut events);
            self.mobs[index] = mob;
            if (mob.x, mob.y, mob.z, mob.yaw) != before {
                events.moved.push(mob);
            }
        }
        self.breed_pairs(&mut allocate, &mut events);
        // Lo que murió este tic (también lo que mataron los jugadores entre tics).
        events.deaths.extend(self.take_pending_deaths());
        self.mob_tick_micros = started.elapsed().as_micros() as u64;
        events
    }

    /// Las pasivas aparecen en la hierba de la llanura, como antes.
    fn spawn_passive(&mut self, players: &[MobTarget], allocate: &mut impl FnMut() -> i32, events: &mut MobEvents) {
        let natural = self
            .mobs
            .iter()
            .filter(|mob| !mob.persistent && !mob.kind.is_monster())
            .count();
        if players.is_empty() || natural >= mobs::MAX_MOBS || self.random_unit() >= mobs::SPAWN_CHANCE {
            return;
        }
        let player = players[self.random_index(players.len())];
        let (x, z) = self.ring_point(player.x, player.z);
        let simulated = self.is_simulated(BlockCoord::new(x, 0, z));
        if let Some(y) = self.walkable_ground(x, z).filter(|_| simulated) {
            let kind = MobKind::PASSIVE[self.random_index(MobKind::PASSIVE.len())];
            let mob = Mob::new(allocate(), kind, f64::from(x) + 0.5, y, f64::from(z) + 0.5);
            self.mobs.push(mob);
            events.added.push(mob);
        }
    }

    /// Un punto al azar entre 24 y 48 bloques de `(x, z)`.
    fn ring_point(&mut self, x: f64, z: f64) -> (i32, i32) {
        let angle = self.random_unit() * std::f64::consts::TAU;
        let span = mobs::SPAWN_MAX_DISTANCE - mobs::SPAWN_MIN_DISTANCE;
        let distance = mobs::SPAWN_MIN_DISTANCE + self.random_unit() * span;
        (
            (x + angle.cos() * distance).floor() as i32,
            (z + angle.sin() * distance).floor() as i32,
        )
    }

    /// Los monstruos salen donde está oscuro: en cuevas o de noche, con su tope.
    fn spawn_monster(&mut self, players: &[MobTarget], allocate: &mut impl FnMut() -> i32, events: &mut MobEvents) {
        let real: Vec<MobTarget> = players.iter().copied().filter(|player| !player.y.is_nan()).collect();
        if real.is_empty() {
            return;
        }
        let natural = self
            .mobs
            .iter()
            .filter(|mob| !mob.persistent && mob.kind.is_monster())
            .count();
        if natural >= spawning::monster_cap(real.len()) || self.random_unit() >= mobs::MONSTER_SPAWN_CHANCE {
            return;
        }
        let player = real[self.random_index(real.len())];
        let (x, z) = self.ring_point(player.x, player.z);
        if !self.is_simulated(BlockCoord::new(x, 0, z)) {
            return;
        }
        let chunk = (x.div_euclid(16), z.div_euclid(16));
        let Some(column) = self.terrain.get(&chunk).map(|terrain| terrain.column(x, z)) else {
            return;
        };
        // Como `NaturalSpawner.getRandomPosWithin`: una altura al azar bajo la superficie.
        let top = column.height + 1;
        let low = (player.y as i32 - 40).max(MIN_Y + 1);
        if top <= low {
            return;
        }
        let y = low + self.random_index((top - low + 1) as usize) as i32;
        let Some(feet) = self.floor_near(x, y, z, 8) else {
            return;
        };
        let at = BlockCoord::new(x, feet, z);
        let too_close = real.iter().any(|player| {
            let (dx, dy, dz) = (player.x - f64::from(x), player.y - f64::from(feet), player.z - f64::from(z));
            dx * dx + dy * dy + dz * dz < mobs::SPAWN_MIN_DISTANCE * mobs::SPAWN_MIN_DISTANCE
        });
        if too_close {
            return;
        }
        let Some((sky, block)) = self.light_levels_at(at) else {
            return;
        };
        let sky_roll = self.random_index(32) as i32;
        let light_roll = self.random_index(8) as i32;
        if !spawning::dark_enough(sky, block, ai::sky_darken(self.time), sky_roll, light_roll) {
            return;
        }
        let kind = spawning::pick_monster(self.random_unit());
        let mob = Mob::new(allocate(), kind, f64::from(x) + 0.5, f64::from(feet), f64::from(z) + 0.5);
        self.mobs.push(mob);
        events.added.push(mob);
    }

    /// Un tic de una criatura viva: relojes, fuego, objetivo, ataque y movimiento.
    fn think(
        &mut self,
        mob: &mut Mob,
        players: &[MobTarget],
        day: bool,
        difficulty: i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut MobEvents,
    ) {
        mob.hurt.tick(1);
        mob.attack_cooldown = mob.attack_cooldown.saturating_sub(1);
        mob.panic_ticks = mob.panic_ticks.saturating_sub(1);
        mob.love_ticks = mob.love_ticks.saturating_sub(1);
        if let Some(blame) = mob.blame.as_mut() {
            blame.ticks = blame.ticks.saturating_sub(1);
            if blame.ticks == 0 {
                mob.blame = None;
            }
        }
        if mob.age < 0 {
            mob.age += 1;
            if mob.age == 0 {
                events.data.push(ClientboundPacket::Combat(packets::CombatPacket::EntityData {
                    entity_id: mob.entity_id,
                    values: vec![(mobs::DATA_BABY, packets::DataValue::Bool(false))],
                }));
            }
        } else if mob.age > 0 {
            mob.age -= 1;
        }
        self.burn(mob, day, events);
        if !mob.is_alive() {
            return;
        }

        // Ruido de vez en cuando (`Mob.playAmbientSound`).
        let sound = mob.kind.stats().sounds;
        if !sound.ambient.is_empty() && self.random_unit() < 1.0 / 120.0 {
            events.sounds.push((mob.entity_id, sound.ambient, sound.source));
        }
        // La gallina pone un huevo cada 5 a 10 minutos.
        if mob.kind == MobKind::Chicken && !mob.is_baby() {
            mob.egg_ticks = mob.egg_ticks.saturating_sub(1);
            if mob.egg_ticks == 0 {
                mob.egg_ticks = 6_000 + self.random_index(6_000) as u32;
                if let Some(egg) = mc_registry::domain::item_registry::item_id("egg") {
                    events.laid.push((mob.x, mob.y + 0.5, mob.z, egg));
                    events.sounds.push((mob.entity_id, "minecraft:entity.chicken.egg", packets::SoundSource::Neutral));
                }
            }
        }

        if mob.kind == MobKind::Shulker {
            self.think_shulker(mob, players, difficulty, allocate, events);
            return;
        }
        // El enderman se enfada con quien lo mira.
        if mob.kind == MobKind::Enderman && mob.provoked_by.is_none() {
            if let Some(player) = players.iter().find(|player| player.vulnerable && ai::stared_at(mob, player)) {
                mob.provoked_by = Some(player.entity_id);
                events.sounds.push((mob.entity_id, "minecraft:entity.enderman.stare", packets::SoundSource::Hostile));
            }
        }
        mob.target = ai::choose_target(mob, players, day);
        let target = mob
            .target
            .and_then(|id| players.iter().find(|player| player.entity_id == id).copied());

        if mob.kind == MobKind::Enderman && target.is_none() {
            if let Some((mite_id, mx, my, mz)) = self.nearest_endermite(mob) {
                self.face(mob, mx, mz);
                let dist_sq = (mx - mob.x).powi(2) + (my - mob.y).powi(2) + (mz - mob.z).powi(2);
                if dist_sq <= 2.25 {
                    mob.velocity.0 = 0.0;
                    mob.velocity.2 = 0.0;
                    if mob.attack_cooldown == 0 {
                        mob.attack_cooldown = ai::MELEE_COOLDOWN;
                        let mut hit = MobHit::new(mob.kind.stats().attack_damage, DamageKind::MobAttack);
                        hit.source = Some((mob.x, mob.y, mob.z));
                        if let Some(hurt) = self.hurt_mob(mite_id, hit) {
                            if hurt.full {
                                events.hurt.push((mite_id, DamageKind::MobAttack));
                            }
                        }
                    }
                    self.move_body(mob, None, events);
                } else {
                    let intent = self
                        .travel_heading(mob, (mx, mz))
                        .map(|dir| (dir, mob_body::walk_accel(mob.kind.stats().speed)));
                    self.move_body(mob, intent, events);
                }
                return;
            }
        }

        let stats = mob.kind.stats();
        let mut intent: Option<((f64, f64), f64)> = None;
        match (target, mob.kind) {
            (Some(target), MobKind::Creeper) => {
                let distance = ai::distance(mob, &target);
                let before = mob.swell;
                mob.swell = ai::creeper_swell(mob.swell, Some(distance));
                if before == 0 && mob.swell > 0 {
                    events.sounds.push((mob.entity_id, "minecraft:entity.creeper.primed", packets::SoundSource::Hostile));
                }
                if (before > 0) != (mob.swell > before) || before == 0 && mob.swell > 0 {
                    let direction = if mob.swell > before { 1 } else { -1 };
                    events.data.push(swell_packet(mob.entity_id, direction));
                }
                if mob.swell >= ai::CREEPER_FUSE {
                    events.explosions.push(mobs::MobExplosion {
                        mob_id: mob.entity_id,
                        center: (mob.x, mob.y, mob.z),
                        radius: ai::CREEPER_RADIUS,
                    });
                    // Explota y desaparece sin animación de muerte ni botín.
                    mob.dying = Some(mobs::DEATH_TICKS);
                    events.removed.push(mob.entity_id);
                    return;
                }
                if mob.swell == 0 {
                    intent = self
                        .travel_heading(mob, (target.x, target.z))
                        .map(|dir| (dir, mob_body::walk_accel(stats.speed)));
                }
                self.face(mob, target.x, target.z);
            }
            (Some(target), MobKind::Skeleton) => {
                let distance = ai::distance(mob, &target);
                if distance > 12.0 {
                    intent = self
                        .travel_heading(mob, (target.x, target.z))
                        .map(|dir| (dir, mob_body::walk_accel(stats.speed)));
                } else if distance < 5.0 {
                    intent = self.retreat_heading(mob, (target.x, target.z), stats.speed * 0.5);
                }
                self.face(mob, target.x, target.z);
                if distance <= ai::BOW_RANGE && mob.attack_cooldown == 0 {
                    mob.attack_cooldown = ai::bow_cooldown(difficulty);
                    self.shoot_arrow(mob, &target, difficulty, allocate, events);
                    events.sounds.push((mob.entity_id, "minecraft:entity.skeleton.shoot", packets::SoundSource::Hostile));
                }
            }
            (Some(target), _) => {
                let in_reach = ai::in_melee_reach(mob, &target);
                if in_reach {
                    // El mundo no resuelve choques entre criaturas y jugadores. Si
                    // seguimos persiguiendo el centro del jugador, lo atravesamos y
                    // damos la vuelta una y otra vez.
                    mob.velocity.0 = 0.0;
                    mob.velocity.2 = 0.0;
                } else {
                    intent = self
                        .travel_heading(mob, (target.x, target.z))
                        .map(|dir| (dir, mob_body::walk_accel(stats.speed)));
                }
                self.face(mob, target.x, target.z);
                if in_reach && mob.attack_cooldown == 0 && stats.attack_damage > 0.0 {
                    mob.attack_cooldown = ai::MELEE_COOLDOWN;
                    events.attacks.push(mobs::MobAttack {
                        mob_id: mob.entity_id,
                        kind: mob.kind,
                        target: target.entity_id,
                        damage: stats.attack_damage,
                        from: (mob.x, mob.y, mob.z),
                    });
                }
            }
            (None, _) => {
                if mob.kind == MobKind::Creeper && mob.swell > 0 {
                    mob.swell = ai::creeper_swell(mob.swell, None);
                    if mob.swell == 0 {
                        events.data.push(swell_packet(mob.entity_id, -1));
                    }
                }
                if mob.panic_ticks > 0 {
                    intent = self.panic_heading(mob).map(|dir| (dir, mob_body::walk_accel(stats.speed * stats.panic_speed)));
                } else if mob.love_ticks > 0 {
                    intent = self.partner_heading(mob).map(|dir| (dir, mob_body::walk_accel(stats.speed)));
                } else {
                    intent = self.wander_heading(mob).map(|dir| (dir, mob_body::walk_accel(stats.speed)));
                }
            }
        }
        let intended_heading = intent.map(|((dx, dz), _)| (dx, dz));
        let before_move = (mob.x, mob.z);
        self.move_body(mob, intent, events);
        // No gires hacia una ruta que el cuerpo no pudo recorrer. Contra una pared,
        // la ruta puede cambiar cada tic y el mob terminaba rotando sin desplazarse.
        if mob.target.is_none()
            && (mob.x - before_move.0).hypot(mob.z - before_move.1) > 0.001
        {
            if let Some((dx, dz)) = intended_heading {
                mob.yaw = ai::yaw_towards(dx, dz);
            }
        }
    }

    /// Mira hacia un punto del plano.
    fn face(&self, mob: &mut Mob, x: f64, z: f64) {
        if let Some((dx, dz)) = ai::heading((mob.x, mob.z), (x, z)) {
            mob.yaw = ai::yaw_towards(dx, dz);
        }
    }

    fn nearest_endermite(&self, mob: &Mob) -> Option<(i32, f64, f64, f64)> {
        let range_sq = mob.kind.stats().follow_range.powi(2);
        self.mobs
            .iter()
            .filter(|other| other.kind == MobKind::Endermite && other.is_alive())
            .filter_map(|other| {
                let d2 = (other.x - mob.x).powi(2)
                    + (other.y - mob.y).powi(2)
                    + (other.z - mob.z).powi(2);
                (d2 <= range_sq).then_some((d2, other.entity_id, other.x, other.y, other.z))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id, x, y, z)| (id, x, y, z))
    }

    /// Dirección hacia `to`, en línea recta si el paso cabe y rodeando si hay un muro
    /// o, para una pasiva, un precipicio.
    fn travel_heading(&mut self, mob: &mut Mob, to: (f64, f64)) -> Option<(f64, f64)> {
        let allow_drop = mob.kind.is_monster();
        if let Some(dir) = ai::heading((mob.x, mob.z), to) {
            if self.step_fits(mob, dir, allow_drop) {
                mob.route = None;
                mob.route_ttl = 0;
                return Some(dir);
            }
        }
        if mob.route_ttl > 0 {
            if let Some((x, z)) = mob.route {
                let (dx, dz) = (f64::from(x) + 0.5 - mob.x, f64::from(z) + 0.5 - mob.z);
                if dx * dx + dz * dz > 0.2 {
                    mob.route_ttl -= 1;
                    return ai::heading((mob.x, mob.z), (f64::from(x) + 0.5, f64::from(z) + 0.5));
                }
            }
        }
        let body_blocks = mob.size().1.ceil().max(1.0) as i32;
        let feet_y = path::grounded_feet(
            mob.x.floor() as i32,
            mob.z.floor() as i32,
            mob.y.floor() as i32,
            body_blocks,
            allow_drop,
            &|x, y, z| self.cell_kind(x, y, z),
        );
        let origin = (mob.x.floor() as i32, feet_y, mob.z.floor() as i32);
        let goal = (to.0.floor() as i32, to.1.floor() as i32);
        let next = path::next_step(origin, goal, body_blocks, allow_drop, |x, y, z| self.cell_kind(x, y, z));
        let Some((x, y, z)) = next else {
            mob.route = None;
            mob.route_ttl = 0;
            return None;
        };
        mob.route = Some((x, z));
        mob.route_ttl = 8;
        if y > feet_y {
            mob.jump = true;
        }
        ai::heading((mob.x, mob.z), (f64::from(x) + 0.5, f64::from(z) + 0.5))
    }

    /// Se aleja de un punto: el esqueleto cuando el jugador está demasiado cerca.
    fn retreat_heading(&mut self, mob: &mut Mob, from: (f64, f64), speed: f64) -> Option<((f64, f64), f64)> {
        let (dx, dz) = ai::heading(from, (mob.x, mob.z))?;
        let to = (mob.x + dx * 8.0, mob.z + dz * 8.0);
        self.travel_heading(mob, to).map(|dir| (dir, mob_body::walk_accel(speed)))
    }

    /// El paso de 0,7 bloques en esa dirección tiene suelo y sitio para el cuerpo.
    fn step_fits(&self, mob: &Mob, dir: (f64, f64), allow_drop: bool) -> bool {
        let x = (mob.x + dir.0 * 0.7).floor() as i32;
        let z = (mob.z + dir.1 * 0.7).floor() as i32;
        if x == mob.x.floor() as i32 && z == mob.z.floor() as i32 {
            return true;
        }
        let body_blocks = mob.size().1.ceil().max(1.0) as i32;
        let feet = path::grounded_feet(
            mob.x.floor() as i32,
            mob.z.floor() as i32,
            mob.y.floor() as i32,
            body_blocks,
            allow_drop,
            &|x, y, z| self.cell_kind(x, y, z),
        );
        path::stand_y(x, z, feet, body_blocks, allow_drop, &|x, y, z| self.cell_kind(x, y, z)).is_some()
    }
}

/// Aviso de la mecha del creeper: 1 se hincha, -1 se deshincha.
fn swell_packet(entity_id: i32, direction: i32) -> ClientboundPacket {
    ClientboundPacket::Combat(packets::CombatPacket::EntityData {
        entity_id,
        values: vec![(mobs::DATA_CREEPER_SWELL_DIR, packets::DataValue::Int(direction))],
    })
}
include!("creatures/cell_kind_to_random_index.rs");
include!("creatures/mobs_appear_on_grass_to_a_zombie_drowns_when.rs");
