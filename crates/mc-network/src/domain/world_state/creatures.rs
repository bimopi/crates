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
        if self.dimension == super::dimensions::Dimension::Overworld {
            self.spawn_passive(players, &mut allocate, &mut events);
            if difficulty > 0 {
                self.spawn_monster(players, &mut allocate, &mut events);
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
                    self.shoot_arrow(mob, &target, difficulty, allocate);
                    events.sounds.push((mob.entity_id, "minecraft:entity.skeleton.shoot", packets::SoundSource::Hostile));
                }
            }
            (Some(target), _) => {
                intent = self
                    .travel_heading(mob, (target.x, target.z))
                    .map(|dir| (dir, mob_body::walk_accel(stats.speed)));
                self.face(mob, target.x, target.z);
                if ai::in_melee_reach(mob, &target) && mob.attack_cooldown == 0 && stats.attack_damage > 0.0 {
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
        if let Some(((dx, dz), _)) = intent {
            if mob.target.is_none() {
                mob.yaw = ai::yaw_towards(dx, dz);
            }
        }
        self.move_body(mob, intent, events);
    }

    /// Mira hacia un punto del plano.
    fn face(&self, mob: &mut Mob, x: f64, z: f64) {
        if let Some((dx, dz)) = ai::heading((mob.x, mob.z), (x, z)) {
            mob.yaw = ai::yaw_towards(dx, dz);
        }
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
        let feet_y = mob.y.floor() as i32;
        let origin = (mob.x.floor() as i32, feet_y, mob.z.floor() as i32);
        let goal = (to.0.floor() as i32, to.1.floor() as i32);
        let body_blocks = mob.size().1.ceil().max(1.0) as i32;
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
        path::stand_y(x, z, mob.y.floor() as i32, body_blocks, allow_drop, &|x, y, z| self.cell_kind(x, y, z)).is_some()
    }

    /// Aire, sólido o agua, para el camino.
    fn cell_kind(&self, x: i32, y: i32, z: i32) -> u8 {
        let position = BlockCoord::new(x, y, z);
        let state = self.block_state(position);
        if fluid::is_water(state) {
            path::WATER
        } else if self.blocks_movement(position) {
            path::SOLID
        } else {
            path::AIR
        }
    }

    /// Mueve el cuerpo con gravedad y choques; salta si el paso choca con un bloque.
    fn move_body(&mut self, mob: &mut Mob, intent: Option<((f64, f64), f64)>, events: &mut MobEvents) {
        let (width, height) = mob.size();
        let mut body = Body {
            x: mob.x,
            y: mob.y,
            z: mob.z,
            velocity: mob.velocity,
            on_ground: mob.on_ground,
            width,
            height,
        };
        if mob.jump && mob.on_ground && mob.wander.is_some() && !mob.kind.is_monster() {
            mob.wander_jump_origin = Some((mob.x, mob.z));
        }
        let moved = body.step(intent, mob.jump, |cell| self.blocks_movement(cell));
        // Si el paso chocó con un bloque, salta en el siguiente tic (`JumpControl`).
        mob.jump = moved.blocked && intent.is_some() && body.on_ground;
        if moved.blocked {
            mob.route = None;
            mob.route_ttl = 0;
        }
        if body.on_ground {
            if let Some((x, z)) = mob.wander_jump_origin.take() {
                if (body.x - x).hypot(body.z - z) < 0.2 {
                    mob.wander = None;
                    mob.idle_ticks = mobs::BLOCKED_PAUSE_TICKS;
                    mob.jump = false;
                    body.velocity.0 = 0.0;
                    body.velocity.2 = 0.0;
                }
            }
        }
        let in_water = self.mob_in_water(mob, body.x, body.y, body.z);
        if in_water {
            // Flota: el agua empuja hacia arriba y frena.
            body.velocity.1 = (body.velocity.1 + 0.1).min(0.1);
            body.velocity.0 *= 0.8;
            body.velocity.2 *= 0.8;
        }
        let descended = (mob.y - body.y).max(0.0) as f32;
        let (fall_distance, fall_damage) = if in_water {
            (0.0, 0.0)
        } else {
            survival::step_fall(mob.fall_distance, descended, body.on_ground)
        };
        mob.x = body.x;
        mob.y = body.y;
        mob.z = body.z;
        mob.velocity = body.velocity;
        mob.on_ground = body.on_ground;
        mob.fall_distance = fall_distance;
        if mob.y < f64::from(MIN_Y - 64) {
            mob.dying = Some(mobs::DEATH_TICKS);
            return;
        }
        self.suffer(mob, fall_damage, DamageKind::Fall, events);
        self.breathe(mob, events);
    }

    /// La cabeza bajo el agua gasta aire; al acabarse, dos puntos de vida cada segundo.
    fn breathe(&mut self, mob: &mut Mob, events: &mut MobEvents) {
        if !mob.is_alive() {
            return;
        }
        let height = mob.size().1;
        let eye_y = mob.y + height * 0.85;
        let eyes = fluid::is_water(self.block_state(BlockCoord::new(
            mob.x.floor() as i32,
            eye_y.floor() as i32,
            mob.z.floor() as i32,
        )));
        let mut damage = 0.0;
        if eyes {
            mob.air -= 1;
            if mob.air == -20 {
                mob.air = 0;
                damage = survival::DROWN_DAMAGE;
            }
        } else if mob.air < survival::MAX_AIR {
            mob.air = (mob.air + survival::AIR_REGEN).min(survival::MAX_AIR);
        }
        self.suffer(mob, damage, DamageKind::Drown, events);
    }

    fn mob_in_water(&self, mob: &Mob, x: f64, y: f64, z: f64) -> bool {
        let (width, height) = mob.size();
        let half = width * 0.5;
        self.box_hits(
            (x - half, y + 0.001, z - half),
            (x + half, y + height - 0.001, z + half),
            |cell| fluid::is_water(self.block_state(cell)),
        )
    }

    fn suffer(&mut self, mob: &mut Mob, amount: f32, kind: DamageKind, events: &mut MobEvents) {
        if amount <= 0.0 || !mob.is_alive() {
            return;
        }
        let id = mob.entity_id;
        let Some(index) = self.mobs.iter().position(|other| other.entity_id == id) else {
            return;
        };
        self.mobs[index] = *mob;
        if let Some(hurt) = self.hurt_mob(id, MobHit::new(amount, kind)) {
            *mob = hurt.mob;
            if hurt.full {
                events.hurt.push((id, kind));
            }
        }
    }

    /// Los muertos vivientes arden al sol; el fuego quita uno por segundo.
    fn burn(&mut self, mob: &mut Mob, day: bool, events: &mut MobEvents) {
        let was_burning = mob.fire_ticks > 0;
        let (width, height) = mob.size();
        let half = width * 0.5;
        let min = (mob.x - half, mob.y + 0.001, mob.z - half);
        let max = (mob.x + half, mob.y + height - 0.001, mob.z + half);
        if self.box_hits(min, max, |cell| {
            fluid::is_water(self.block_state(cell))
                || super::block_state::get(self.block_state(cell), "waterlogged") == Some("true")
        }) {
            mob.fire_ticks = 0;
            if was_burning {
                events.data.push(ClientboundPacket::Combat(packets::CombatPacket::EntityData {
                    entity_id: mob.entity_id,
                    values: vec![(mobs::DATA_SHARED_FLAGS, packets::DataValue::Byte(0))],
                }));
            }
            return;
        }
        let lava = self.box_hits(min, max, |cell| fluid::is_lava(self.block_state(cell)));
        let touching_fire = self.box_hits(min, max, |cell| super::fire::is_fire(self.block_state(cell)));
        if lava {
            mob.fire_ticks = mob.fire_ticks.max(300);
        } else if touching_fire {
            mob.fire_ticks = mob.fire_ticks.max(160);
        }
        if mob.kind.stats().burns_in_daylight && day && !mob.is_baby() && self.weather == weather::CLEAR {
            let head = BlockCoord::new(mob.x.floor() as i32, (mob.y + mob.size().1 - 0.2).floor() as i32, mob.z.floor() as i32);
            if self.sees_sky(head) && self.random_unit() * 30.0 < 1.2 {
                mob.fire_ticks = mob.fire_ticks.max(160);
            }
        }
        if mob.fire_ticks > 0 {
            if lava || touching_fire || mob.fire_ticks % 20 == 0 {
                let (amount, kind) = if lava {
                    (4.0, DamageKind::Lava)
                } else if touching_fire {
                    (1.0, DamageKind::InFire)
                } else {
                    (1.0, DamageKind::OnFire)
                };
                let id = mob.entity_id;
                let index = self.mobs.iter().position(|other| other.entity_id == id);
                if let Some(index) = index {
                    self.mobs[index] = *mob;
                     if let Some(hurt) = self.hurt_mob(id, MobHit::new(amount, kind)) {
                        *mob = hurt.mob;
                        if hurt.full {
                             events.hurt.push((id, kind));
                        }
                    }
                }
            }
            mob.fire_ticks -= 1;
        }
        if was_burning != (mob.fire_ticks > 0) {
            let flags = if mob.fire_ticks > 0 { mobs::FLAG_ON_FIRE } else { 0 };
            events.data.push(ClientboundPacket::Combat(packets::CombatPacket::EntityData {
                entity_id: mob.entity_id,
                values: vec![(mobs::DATA_SHARED_FLAGS, packets::DataValue::Byte(flags))],
            }));
        }
    }

    /// Huye del jugador que la golpeó, o hacia un lado al azar.
    fn panic_heading(&mut self, mob: &mut Mob) -> Option<(f64, f64)> {
        if mob.wander.is_none() || self.random_unit() < 0.05 {
            let dx = (self.random_unit() * 2.0 - 1.0) * 8.0;
            let dz = (self.random_unit() * 2.0 - 1.0) * 8.0;
            mob.wander = Some((mob.x + dx, mob.z + dz));
        }
        let to = mob.wander?;
        self.travel_heading(mob, to)
    }

    /// Va hacia la pareja enamorada más cercana de su especie.
    fn partner_heading(&mut self, mob: &mut Mob) -> Option<(f64, f64)> {
        let to = self
            .mobs
            .iter()
            .filter(|other| {
                other.entity_id != mob.entity_id
                    && other.kind == mob.kind
                    && other.love_ticks > 0
                    && other.is_alive()
                    && (other.x - mob.x).powi(2) + (other.z - mob.z).powi(2) < 64.0
            })
            .min_by(|a, b| {
                let da = (a.x - mob.x).powi(2) + (a.z - mob.z).powi(2);
                let db = (b.x - mob.x).powi(2) + (b.z - mob.z).powi(2);
                da.total_cmp(&db)
            })
            .map(|other| (other.x, other.z))?;
        self.travel_heading(mob, to)
    }

    /// Paseo tranquilo: quieta un rato, luego hacia un punto cercano.
    fn wander_heading(&mut self, mob: &mut Mob) -> Option<(f64, f64)> {
        if mob.idle_ticks > 0 {
            mob.idle_ticks -= 1;
            return None;
        }
        let Some(to) = mob.wander else {
            if self.random_unit() < mobs::WANDER_CHANCE {
                let dx = (self.random_unit() * 2.0 - 1.0) * mobs::WANDER_RADIUS;
                let dz = (self.random_unit() * 2.0 - 1.0) * mobs::WANDER_RADIUS;
                mob.wander = Some((mob.x + dx, mob.z + dz));
            }
            return None;
        };
        let (dx, dz) = (to.0 - mob.x, to.1 - mob.z);
        if dx * dx + dz * dz < 0.25 {
            mob.wander = None;
            let span = mobs::IDLE_MAX_TICKS - mobs::IDLE_MIN_TICKS;
            mob.idle_ticks = mobs::IDLE_MIN_TICKS + (self.random_unit() * f64::from(span)) as u32;
            return None;
        }
        // El mismo camino que la persecución: recto si cabe, rodeo si hay muro y,
        // si no hay forma de llegar, se para y piensa otro punto.
        let heading = self.travel_heading(mob, to);
        if heading.is_none() {
            mob.wander = None;
            mob.idle_ticks = mobs::BLOCKED_PAUSE_TICKS;
        }
        heading
    }

    /// Dispara una flecha del esqueleto hacia su objetivo.
    fn shoot_arrow(&mut self, mob: &Mob, target: &MobTarget, difficulty: i32, allocate: &mut impl FnMut() -> i32) {
        let from = (mob.x, mob.y + 1.74 - 0.1, mob.z);
        let direction = ai::aim_arrow(from, target);
        let gaussians = [self.random_gaussian(), self.random_gaussian(), self.random_gaussian()];
        let velocity = super::projectiles::aimed_velocity(
            direction,
            ai::SKELETON_ARROW_POWER,
            ai::skeleton_inaccuracy(difficulty),
            gaussians,
        );
        let mut arrow = Projectile::new(allocate(), ProjectileKind::Arrow, Shooter::Mob(mob.entity_id), from, velocity);
        // `AbstractSkeleton.getArrow`: el daño sube con la dificultad.
        arrow.damage = 2.0 + f64::from(difficulty) * 0.11 + self.random_gaussian() * 0.25;
        self.spawn_projectile(arrow);
    }

    /// Dos enamoradas de la misma especie juntas tienen una cría (`BreedGoal`).
    fn breed_pairs(&mut self, allocate: &mut impl FnMut() -> i32, events: &mut MobEvents) {
        let lovers: Vec<usize> = (0..self.mobs.len())
            .filter(|&index| self.mobs[index].love_ticks > 0 && self.mobs[index].is_alive())
            .collect();
        for (position, &first) in lovers.iter().enumerate() {
            for &second in &lovers[position + 1..] {
                let (a, b) = (self.mobs[first], self.mobs[second]);
                if a.kind != b.kind || a.love_ticks == 0 || b.love_ticks == 0 {
                    continue;
                }
                let close = (a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2) < 3.0 * 3.0;
                if !close {
                    continue;
                }
                for index in [first, second] {
                    self.mobs[index].love_ticks = 0;
                    self.mobs[index].age = mobs::BREED_COOLDOWN;
                }
                let mut baby = Mob::new(allocate(), a.kind, a.x, a.y, a.z);
                baby.age = mobs::BABY_AGE;
                baby.persistent = a.persistent || b.persistent;
                self.mobs.push(baby);
                events.added.push(baby);
                // `Animal.finalizeSpawnChildFromBreeding`: 1 a 7 de experiencia.
                let points = 1 + self.random_index(7) as i32;
                events.experience.push((a.x, a.y, a.z, points));
            }
        }
    }

    /// Dar de comer a un animal: se enamora si es adulto y no está esperando, o una
    /// cría crece un 10 %. Devuelve si se comió el objeto.
    pub fn feed_mob(&mut self, entity_id: i32, item_id: i32) -> Option<(Mob, bool)> {
        let index = self
            .mobs
            .iter()
            .position(|mob| mob.entity_id == entity_id && mob.is_alive())?;
        let mut mob = self.mobs[index];
        if !mob.kind.eats(item_id) {
            return None;
        }
        let mut loved = false;
        if mob.is_baby() {
            mob.age = (mob.age + (-mob.age) / 10).min(0);
        } else if mob.age == 0 && mob.love_ticks == 0 {
            mob.love_ticks = mobs::LOVE_TICKS;
            loved = true;
        } else {
            return None;
        }
        self.mobs[index] = mob;
        Some((mob, loved))
    }

    /// Invoca una criatura persistente en `position` (un huevo de aparición). Cae hasta
    /// apoyarse en el primer bloque sólido de debajo, como un spawn en vanilla.
    pub fn summon_mob(&mut self, kind: MobKind, position: BlockCoord, entity_id: i32) -> Mob {
        let mut y = position.y;
        // El pasto y el agua no sostienen: se baja hasta un bloque que sí frena.
        while y > MIN_Y && !self.blocks_movement(BlockCoord::new(position.x, y - 1, position.z)) {
            y -= 1;
        }
        let mut mob = Mob::new(
            entity_id,
            kind,
            f64::from(position.x) + 0.5,
            f64::from(y),
            f64::from(position.z) + 0.5,
        );
        mob.persistent = true;
        self.mobs.push(mob);
        mob
    }

    /// Quita todas las criaturas y devuelve sus ids para anunciarlo.
    pub fn clear_mobs(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.mobs)
            .iter()
            .map(|mob| mob.entity_id)
            .collect()
    }

    /// Cuántas criaturas hay, cuál chunk tiene más y lo que costó el último tic.
    pub fn mob_stats(&self) -> MobStats {
        let mut per_chunk: HashMap<(i32, i32), usize> = HashMap::new();
        for mob in &self.mobs {
            let chunk = (chunk_coord(mob.x), chunk_coord(mob.z));
            *per_chunk.entry(chunk).or_insert(0) += 1;
        }
        let busiest_chunk = per_chunk
            .into_iter()
            .max_by_key(|&(chunk, count)| (count, std::cmp::Reverse(chunk)));
        MobStats {
            total: self.mobs.len(),
            persistent: self.mobs.iter().filter(|mob| mob.persistent).count(),
            busiest_chunk,
            tick_micros: self.mob_tick_micros,
        }
    }

    fn next_random(&mut self) -> u64 {
        let mut value = self.rng;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.rng = value;
        value
    }

    /// Número en [0, 1).
    fn random_unit(&mut self) -> f64 {
        (self.next_random() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn random_index(&mut self, len: usize) -> usize {
        (self.next_random() % len as u64) as usize
    }
}

/// Aviso de la mecha del creeper: 1 se hincha, -1 se deshincha.
fn swell_packet(entity_id: i32, direction: i32) -> ClientboundPacket {
    ClientboundPacket::Combat(packets::CombatPacket::EntityData {
        entity_id,
        values: vec![(mobs::DATA_CREEPER_SWELL_DIR, packets::DataValue::Int(direction))],
    })
}

#[cfg(test)]
mod creature_tests {
    use super::*;

    #[test]
    fn mobs_appear_on_grass_near_a_player_and_leave_when_it_goes_away() {
        let mut world = WorldState::grass_flat();
        let mut next_id = 0;
        let player = [(0.0, 0.0)];
        let mut added = 0;
        for _ in 0..6000 {
            added += world
                .step_mobs(&player, || {
                    next_id += 1;
                    next_id
                })
                .added
                .len();
        }
        let mobs = world.mobs();
        assert!(added > 0, "ningún spawn en 6000 tics");
        for mob in &mobs {
            let column = world.column_at(mob.x.floor() as i32, mob.z.floor() as i32);
            assert!(column.biome.grassy(), "{:?}", column.biome);
            let distance = mob.x.hypot(mob.z);
            assert!(distance <= mobs::DESPAWN_DISTANCE, "criatura a {distance:.1}");
        }

        let far = [(10_000.0, 10_000.0)];
        let removed = world
            .step_mobs(&far, || {
                next_id += 1;
                next_id
            })
            .removed
            .len();
        assert_eq!(removed, mobs.len());
    }

    #[test]
    fn summoned_mobs_stay_put_and_are_counted_per_chunk() {
        let mut world = WorldState::grass_flat();
        let surface = world.column_at(0, 0).height + 1;
        let mut next_id = 100;
        for _ in 0..5 {
            next_id += 1;
            let mob = world.summon_mob(MobKind::Cow, BlockCoord::new(0, surface, 0), next_id);
            assert_eq!(mob.y, f64::from(surface));
        }
        next_id += 1;
        world.summon_mob(MobKind::Pig, BlockCoord::new(40, surface, 40), next_id);

        let before = world.mob_stats();
        assert_eq!(before.total, 6);
        assert_eq!(before.persistent, 6);
        assert_eq!(before.busiest_chunk, Some(((0, 0), 5)));

        // Lejos de cualquier jugador, las de huevo se quedan.
        let far = [(10_000.0, 10_000.0)];
        world.step_mobs(&far, || {
            next_id += 1;
            next_id
        });
        assert_eq!(world.mob_stats().persistent, 6);

        let total = world.mob_stats().total;
        let removed = world.clear_mobs();
        assert_eq!(removed.len(), total);
        assert_eq!(world.mob_stats().total, 0);
    }

    #[test]
    fn a_summoned_mob_falls_to_the_first_solid_block_below() {
        let mut world = WorldState::grass_flat();
        let surface = world.column_at(0, 0).height;
        let mob = world.summon_mob(MobKind::Sheep, BlockCoord::new(0, surface + 6, 0), 7);
        assert_eq!(mob.y, f64::from(surface + 1));
    }

    #[test]
    #[ignore]
    fn a_tick_with_a_full_load_of_mobs_is_cheap() {
        let mut world = WorldState::grass_flat();
        let mut next_id = 0;
        let players = [(0.0, 0.0), (30.0, 12.0)];
        let mut ids = || {
            next_id += 1;
            next_id
        };
        for _ in 0..6000 {
            world.step_mobs(&players, &mut ids);
        }
        let started = std::time::Instant::now();
        for _ in 0..1000 {
            world.step_mobs(&players, &mut ids);
        }
        let micros = started.elapsed().as_secs_f64() * 1e6 / 1000.0;
        println!("TICK_MOBS criaturas={} us_por_tic={micros:.1}", world.mobs().len());
    }

    #[test]
    fn walking_mobs_stay_on_the_ground_they_stand_on() {
        let mut world = WorldState::grass_flat();
        let mut next_id = 0;
        let player = [(0.0, 0.0)];
        for _ in 0..20_000 {
            world.step_mobs(&player, || {
                next_id += 1;
                next_id
            });
        }
        for mob in world.mobs() {
            let column = world.column_at(mob.x.floor() as i32, mob.z.floor() as i32);
            assert!(column.biome.grassy(), "{:?}", column.biome);
            assert_eq!(mob.y, terrain::standing_y(column));
        }
    }

    fn survivor(id: i32, x: f64, y: f64, z: f64) -> MobTarget {
        MobTarget {
            entity_id: id,
            x,
            y,
            z,
            yaw: 0.0,
            pitch: 0.0,
            vulnerable: true,
        }
    }

    #[test]
    fn a_zombie_walks_to_a_player_and_hits_it() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        let zombie = world.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 500);
        let player = survivor(1, 6.5, f64::from(surface), 0.5);
        let mut attacks = Vec::new();
        let mut next = 1000;
        for _ in 0..200 {
            let events = world.step_creatures(&[player], || {
                next += 1;
                next
            });
            attacks.extend(events.attacks);
        }
        assert!(!attacks.is_empty(), "el zombi llegó y pegó");
        assert!(attacks.iter().all(|attack| attack.target == 1 && attack.mob_id == zombie.entity_id));
        assert_eq!(attacks[0].damage, 3.0);
        // Un golpe por segundo como mucho.
        assert!(attacks.len() <= 10);
    }

    #[test]
    fn a_creeper_next_to_a_player_explodes() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        world.summon_mob(MobKind::Creeper, BlockCoord::new(0, surface, 0), 600);
        let player = survivor(1, 2.0, f64::from(surface), 0.5);
        let mut exploded = Vec::new();
        for _ in 0..60 {
            exploded.extend(world.step_creatures(&[player], || 9).explosions);
        }
        assert_eq!(exploded.len(), 1);
        assert_eq!(exploded[0].radius, 3.0);
        assert!(world.mob(600).is_none());
    }

    #[test]
    fn a_skeleton_shoots_arrows_at_a_player_in_range() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        world.summon_mob(MobKind::Skeleton, BlockCoord::new(0, surface, 0), 700);
        let player = survivor(1, 10.5, f64::from(surface), 0.5);
        let mut next = 2000;
        for _ in 0..50 {
            world.step_creatures(&[player], || {
                next += 1;
                next
            });
        }
        assert!(!world.projectiles().is_empty(), "disparó");
        let arrow = world.projectiles()[0];
        assert_eq!(arrow.shooter, Shooter::Mob(700));
        assert!(!arrow.pickup);
    }

    #[test]
    fn creative_players_are_ignored_and_monsters_leave_in_peaceful() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        world.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 800);
        let mut creative = survivor(1, 1.0, f64::from(surface), 0.5);
        creative.vulnerable = false;
        let events = world.step_creatures(&[creative], || 9);
        assert!(events.attacks.is_empty());
        assert_eq!(world.mob(800).unwrap().target, None);
        // Los de huevo son persistentes: en pacífico solo se van los naturales.
        let natural = Mob::new(801, MobKind::Zombie, 0.5, f64::from(surface), 3.5);
        world.mobs.push(natural);
        world.set_difficulty(0);
        let events = world.step_creatures(&[creative], || 9);
        assert!(events.removed.contains(&801));
    }

    #[test]
    fn two_fed_cows_have_a_calf_that_grows_up() {
        let mut world = WorldState::grass_flat();
        let surface = world.column_at(0, 0).height + 1;
        let wheat = mc_registry::domain::item_registry::item_id("wheat").unwrap();
        let a = world.summon_mob(MobKind::Cow, BlockCoord::new(0, surface, 0), 900);
        let b = world.summon_mob(MobKind::Cow, BlockCoord::new(1, surface, 0), 901);
        assert!(world.feed_mob(a.entity_id, wheat).unwrap().1);
        assert!(world.feed_mob(b.entity_id, wheat).unwrap().1);
        assert!(world.feed_mob(b.entity_id, wheat).is_none(), "ya está enamorada");
        let mut next = 3000;
        let events = world.step_creatures(&[], || {
            next += 1;
            next
        });
        let calf = events.added.iter().find(|mob| mob.is_baby()).copied().expect("nació una cría");
        assert_eq!(events.experience.len(), 1);
        assert_eq!(world.mob(a.entity_id).unwrap().age, mobs::BREED_COOLDOWN);
        for _ in 0..24_000 {
            world.step_creatures(&[], || 1);
        }
        assert!(!world.mob(calf.entity_id).unwrap().is_baby());
    }

    #[test]
    fn a_killed_mob_dies_in_twenty_ticks_and_reports_its_killer() {
        let mut world = WorldState::grass_flat();
        let surface = world.column_at(0, 0).height + 1;
        let pig = world.summon_mob(MobKind::Pig, BlockCoord::new(0, surface, 0), 950);
        let mut hit = MobHit::new(50.0, DamageKind::PlayerAttack);
        hit.player = Some(4);
        assert!(world.hurt_mob(pig.entity_id, hit).unwrap().died);
        let events = world.step_creatures(&[], || 1);
        assert_eq!(events.deaths.len(), 1);
        assert_eq!(events.deaths[0].killer, Some(4));
        let mut removed = false;
        for _ in 0..25 {
            removed |= world.step_creatures(&[], || 1).removed.contains(&950);
        }
        assert!(removed);
    }

    #[test]
    fn monsters_spawn_in_the_dark_at_night() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        let player = survivor(1, 0.5, f64::from(surface), 0.5);
        let mut next = 0;
        let mut spawned = 0;
        for _ in 0..4000 {
            spawned += world
                .step_creatures(&[player], || {
                    next += 1;
                    next
                })
                .added
                .iter()
                .filter(|mob| mob.kind.is_monster())
                .count();
        }
        assert!(spawned > 0, "de noche salen monstruos");
        let mut day = WorldState::grass_flat();
        day.set_time(6_000);
        let mut spawned = 0;
        for _ in 0..4000 {
            spawned += day
                .step_creatures(&[player], || 1)
                .added
                .iter()
                .filter(|mob| mob.kind.is_monster())
                .count();
        }
        assert_eq!(spawned, 0, "a pleno sol en la superficie no");
    }

    #[test]
    fn a_zombie_walks_around_a_wall() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        let zombie = world.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 510);
        for z in -2..=2 {
            world.set_block_state(BlockCoord::new(2, surface, z), BLOCK_STATE_STONE);
            world.set_block_state(BlockCoord::new(2, surface + 1, z), BLOCK_STATE_STONE);
        }
        let player = survivor(1, 6.5, f64::from(surface), 0.5);
        let mut next = 4000;
        for _ in 0..200 {
            world.step_creatures(&[player], || {
                next += 1;
                next
            });
        }
        let moved = world.mob(zombie.entity_id).unwrap();
        assert!(
            moved.x > 3.0 || moved.z.abs() > 2.0,
            "se quedó contra el muro en ({:.2}, {:.2})",
            moved.x,
            moved.z
        );
    }

    #[test]
    fn a_zombie_takes_fall_damage_from_a_pit() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        let zombie = world.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 520);
        world
            .mobs
            .iter_mut()
            .find(|mob| mob.entity_id == zombie.entity_id)
            .unwrap()
            .idle_ticks = 10_000;
        for x in -4..=4 {
            for z in -4..=4 {
                for y in (surface - 9)..surface {
                    world.set_block_state(BlockCoord::new(x, y, z), BLOCK_STATE_AIR);
                }
            }
        }
        for _ in 0..80 {
            world.step_creatures(&[], || 1);
        }
        let fallen = world.mob(zombie.entity_id).unwrap();
        assert!(fallen.y < f64::from(surface) - 4.0, "no cayó: y={}", fallen.y);
        assert!(fallen.health < 20.0, "salud {}", fallen.health);
    }

    #[test]
    fn a_zombie_drowns_when_its_head_stays_underwater() {
        let mut world = WorldState::grass_flat();
        world.set_time(18_000);
        let surface = world.column_at(0, 0).height + 1;
        let zombie = world.summon_mob(MobKind::Zombie, BlockCoord::new(0, surface, 0), 530);
        world
            .mobs
            .iter_mut()
            .find(|mob| mob.entity_id == zombie.entity_id)
            .unwrap()
            .idle_ticks = 10_000;
        world.set_block_state(BlockCoord::new(0, surface, 0), fluid::WATER);
        world.set_block_state(BlockCoord::new(0, surface + 1, 0), fluid::WATER);
        world.set_block_state(BlockCoord::new(0, surface + 2, 0), BLOCK_STATE_STONE);
        let mut drowned = 0;
        for _ in 0..320 {
            drowned += world
                .step_creatures(&[], || 1)
                .hurt
                .iter()
                .filter(|(_, kind)| *kind == DamageKind::Drown)
                .count();
        }
        let mob = world.mob(zombie.entity_id).unwrap();
        assert_eq!(drowned, 1);
        assert_eq!(mob.health, 18.0);
    }
}
