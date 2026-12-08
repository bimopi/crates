impl WorldState {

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
            if mob.kind == MobKind::Enderman {
                self.suffer(mob, 1.0, DamageKind::Drown, events);
                if mob.is_alive() {
                    mob.provoked_by = None;
                    mob.target = None;
                    if self.teleport_randomly(mob) {
                        events.sounds.push((
                            mob.entity_id,
                            "minecraft:entity.enderman.teleport",
                            packets::SoundSource::Hostile,
                        ));
                        events
                            .entity_events
                            .push((mob.entity_id, packets::EVENT_TELEPORT));
                    }
                }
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
        // La velocidad conserva inercia al soltar la dirección. Ampliar un poco la
        // zona de llegada según esa velocidad evita que el animal pase el punto y
        // gire repetidamente para volver a alcanzarlo.
        let arrival_radius = 0.5 + mob.velocity.0.hypot(mob.velocity.2).min(0.2) * 1.5;
        if dx * dx + dz * dz < arrival_radius * arrival_radius {
            mob.wander = None;
            let span = mobs::IDLE_MAX_TICKS - mobs::IDLE_MIN_TICKS;
            mob.idle_ticks = mobs::IDLE_MIN_TICKS + (self.random_unit() * f64::from(span)) as u32;
            mob.velocity.0 = 0.0;
            mob.velocity.2 = 0.0;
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

    /// IA del Shulker: anclado a una cara sólida, abre la concha y dispara balas guiadas.
    fn think_shulker(
        &mut self,
        mob: &mut Mob,
        players: &[MobTarget],
        difficulty: i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut MobEvents,
    ) {
        mob.velocity = (0.0, 0.0, 0.0);
        mob.on_ground = true;
        let cell = BlockCoord::new(mob.x.floor() as i32, mob.y.floor() as i32, mob.z.floor() as i32);
        mob.x = f64::from(cell.x) + 0.5;
        mob.y = f64::from(cell.y);
        mob.z = f64::from(cell.z) + 0.5;
        if !self.shulker_can_stay(cell, mob.shulker_face) {
            if let Some(face) = (0..6u8).find(|&f| self.shulker_can_stay(cell, f)) {
                mob.shulker_face = face;
                if let Some(pkt) = mobs::data_packet(mob) {
                    events.data.push(pkt);
                }
            } else if self.teleport_shulker(mob) {
                mob.target = None;
                events.sounds.push((
                    mob.entity_id,
                    "minecraft:entity.shulker.teleport",
                    packets::SoundSource::Hostile,
                ));
                if let Some(pkt) = mobs::data_packet(mob) {
                    events.data.push(pkt);
                }
            }
            return;
        }
        // `ShulkerNearestAttackGoal`: si no tiene objetivo, busca un jugador a ≤ 16 bloques
        // y a lo sumo 4,5 bloques a lo largo del eje de anclaje; si ya tiene, sigue hasta 20.
        let keep_target = mob.target.and_then(|id| {
            players
                .iter()
                .find(|player| player.entity_id == id && player.vulnerable && ai::distance(mob, player) < 20.0)
                .copied()
        });
        let target = if let Some(target) = keep_target {
            Some(target)
        } else {
            let axis_ok = |player: &MobTarget| {
                let d = match mob.shulker_face {
                    0 | 1 => (player.y - mob.y).abs(),
                    2 | 3 => (player.z - mob.z).abs(),
                    _ => (player.x - mob.x).abs(),
                };
                d <= 4.5
            };
            let picked = players
                .iter()
                .filter(|player| {
                    player.vulnerable
                        && !player.y.is_nan()
                        && (mob.provoked_by == Some(player.entity_id) || axis_ok(player))
                        && ai::distance(mob, player) <= 16.0
                })
                .min_by(|a, b| ai::distance(mob, a).total_cmp(&ai::distance(mob, b)))
                .copied();
            mob.target = picked.map(|p| p.entity_id);
            picked
        };
        let before_peek = mob.shulker_peek;
        if let Some(target) = target.filter(|_| difficulty > 0) {
            self.face(mob, target.x, target.z);
            mob.shulker_peek = 100;
            mob.shulker_peek_ticks = 0;
            mob.shulker_attack_ticks -= 1;
            if mob.shulker_attack_ticks <= 0 {
                mob.shulker_attack_ticks = 20 + self.random_index(10) as i32 * 10;
                let seed = (self.random_index(u32::MAX as usize) as u64) | 1;
                let bullet = Projectile::shulker_bullet(
                    allocate(),
                    Shooter::Mob(mob.entity_id),
                    (mob.x, mob.y + 0.5, mob.z),
                    target.entity_id,
                    mob.shulker_face,
                    seed,
                );
                self.spawn_projectile(bullet);
                events.spawned_projectiles.push(bullet);
                events.sounds.push((
                    mob.entity_id,
                    "minecraft:entity.shulker.shoot",
                    packets::SoundSource::Hostile,
                ));
            }
        } else if mob.shulker_peek_ticks > 0 {
            mob.shulker_peek_ticks -= 1;
            mob.shulker_peek = 30;
        } else if self.random_index(40) == 0 {
            mob.shulker_peek_ticks = 20 + self.random_index(40) as i32;
            mob.shulker_peek = 30;
        } else {
            mob.shulker_peek = 0;
            mob.shulker_attack_ticks = 20;
        }
        if mob.shulker_peek != before_peek {
            events.data.push(ClientboundPacket::Combat(packets::CombatPacket::EntityData {
                entity_id: mob.entity_id,
                values: vec![(mobs::DATA_SHULKER_PEEK, packets::DataValue::Byte(mob.shulker_peek))],
            }));
            let sound = if mob.shulker_peek == 0 {
                "minecraft:entity.shulker.close"
            } else {
                "minecraft:entity.shulker.open"
            };
            events.sounds.push((mob.entity_id, sound, packets::SoundSource::Hostile));
        }
    }

    /// Dispara una flecha del esqueleto hacia su objetivo.
    fn shoot_arrow(
        &mut self,
        mob: &Mob,
        target: &MobTarget,
        difficulty: i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut MobEvents,
    ) {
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
        events.spawned_projectiles.push(arrow);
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
        self.dirty = true;
        mob
    }

    /// Quita todas las criaturas y devuelve sus ids para anunciarlo.
    pub fn clear_mobs(&mut self) -> Vec<i32> {
        if self.mobs.iter().any(|mob| mob.persistent) {
            self.dirty = true;
        }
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
