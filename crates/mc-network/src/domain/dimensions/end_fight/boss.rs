// Movimiento del dragón, cristales, aliento, re-invocación y bolas de fuego.

impl EndFight {
    fn spawn_boss(
        &mut self,
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        self.spawn_new_dragon(get, allocate, events);
        for (index, spike) in end_spikes(self.seed).into_iter().enumerate() {
            if self.mask & (1 << index) == 0 {
                continue;
            }
            if self.crystals.iter().any(|c| c.spike == Some(index)) {
                continue;
            }
            let crystal = Crystal {
                id: allocate(),
                x: f64::from(spike.x) + 0.5,
                y: f64::from(spike.height + 1),
                z: f64::from(spike.z) + 0.5,
                show_bottom: true,
                beam: None,
                invulnerable: false,
                spike: Some(index),
            };
            let cell = BlockCoord::new(spike.x, spike.height + 1, spike.z);
            if block_state::is(get(cell), "fire") {
                events.blocks.push((cell, 0));
            }
            self.push_crystal_spawn(crystal, events);
            self.crystals.push(crystal);
        }
    }

    fn spawn_new_dragon(
        &mut self,
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        let _ = perch_at(get);
        let (x, y, z) = (0.0, 128.0, 0.0);
        let id = allocate();
        // Las partes del modelo ocupan los ocho ids siguientes. Si no se reservan,
        // el primer cristal nace en `id + 1` y el golpe a la cabeza no llega al dragón.
        for _ in 0..8 {
            let _part = allocate();
        }
        let dragon = Dragon {
            id,
            x,
            y,
            z,
            yaw: 0.0,
            yaw_rate: 0.0,
            health: DRAGON_HEALTH,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            hurt_time: 0,
            invulnerable: 0,
            last_hurt: 0.0,
            history: [(y, 0.0); 64],
            history_head: 0,
            parts: [
                DragonPart::new(1.0, 1.0),
                DragonPart::new(3.0, 3.0),
                DragonPart::new(5.0, 3.0),
                DragonPart::new(2.0, 2.0),
                DragonPart::new(2.0, 2.0),
                DragonPart::new(2.0, 2.0),
                DragonPart::new(4.0, 2.0),
                DragonPart::new(4.0, 2.0),
            ],
        };
        self.phase = PHASE_HOLDING;
        self.phase_time = 0;
        self.sitting_damage = 0.0;
        self.dying = false;
        self.dying_ticks = 0;
        self.in_wall = false;
        self.aim = None;
        self.path.clear();
        self.path_idx = 0;
        self.nodes = None;
        self.nearest_crystal = None;
        self.strafe_target = None;
        self.flame_cloud_id = None;
        self.dragon = Some(dragon);
        self.update_dragon_parts();
        if let Some(placed) = self.dragon {
            events.spawn.push(dragon_body(placed));
        }
        events.boss.push(EndBoss::Add {
            entity_id: id,
            progress: 1.0,
        });
        events.data.push(EndData {
            entity_id: id,
            datum: EndDatum::Phase(i32::from(PHASE_HOLDING)),
        });
        events.sounds.push(("minecraft:entity.ender_dragon.growl", x, y, z));
    }

    fn push_crystal_spawn(&self, crystal: Crystal, events: &mut EndEvents) {
        events.spawn.push(crystal_body(crystal));
        events.data.push(EndData {
            entity_id: crystal.id,
            datum: EndDatum::Crystal {
                show_bottom: crystal.show_bottom,
                beam: crystal.beam,
            },
        });
    }

    /// Coloca un cristal del End (por el jugador sobre obsidiana o bedrock).
    pub fn place_crystal(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
    ) -> EndEvents {
        let mut events = EndEvents::default();
        let crystal = Crystal {
            id: allocate(),
            x,
            y,
            z,
            show_bottom: false,
            beam: None,
            invulnerable: false,
            spike: None,
        };
        self.push_crystal_spawn(crystal, &mut events);
        self.crystals.push(crystal);
        self.changed = true;
        if self.dead && self.respawn.is_none() {
            self.try_respawn(get, &mut events);
        }
        events
    }

    /// ¿Hay alguna entidad o cristal de la pelea ocupando la caja 1×2×1 de `cell`?
    pub fn crystal_space_occupied(&self, cell: BlockCoord) -> bool {
        let min_x = f64::from(cell.x);
        let min_y = f64::from(cell.y);
        let min_z = f64::from(cell.z);
        let max_x = min_x + 1.0;
        let max_y = min_y + 2.0;
        let max_z = min_z + 1.0;
        self.crystals.iter().any(|c| {
            c.x + 1.0 > min_x
                && c.x - 1.0 < max_x
                && c.y + 2.0 > min_y
                && c.y < max_y
                && c.z + 1.0 > min_z
                && c.z - 1.0 < max_z
        }) || self.dragon.is_some_and(|d| {
            d.x + 8.0 > min_x
                && d.x - 8.0 < max_x
                && d.y + 8.0 > min_y
                && d.y < max_y
                && d.z + 8.0 > min_z
                && d.z - 8.0 < max_z
        })
    }

    fn heal(&mut self, events: &mut EndEvents) {
        // `EnderDragon.checkCrystals`: +1 cada 10 tics solo si hay un cristal vivo a ≤32 bloques.
        if self.clock % 10 != 0 {
            return;
        }
        let Some(dragon) = self.dragon.as_mut() else {
            return;
        };
        self.nearest_crystal = self
            .crystals
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let d2 = (dragon.x - c.x).powi(2) + (dragon.y - c.y).powi(2) + (dragon.z - c.z).powi(2);
                (d2 <= 32.0 * 32.0).then_some((i, d2))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        if self.nearest_crystal.is_none() || dragon.health >= DRAGON_HEALTH {
            return;
        }
        dragon.health = (dragon.health + 1.0).min(DRAGON_HEALTH);
        let entity_id = dragon.id;
        let progress = dragon.health / DRAGON_HEALTH;
        events.boss.push(EndBoss::Progress { entity_id, progress });
    }

    fn hurt_dragon(
        &mut self,
        id: i32,
        part: i32,
        eye: (f64, f64, f64),
        damage: f32,
        is_arrow: bool,
        get: &impl Fn(BlockCoord) -> i32,
    ) -> bool {
        self.hurt_dragon_with(id, part, eye, damage, is_arrow, false, get)
    }

    fn hurt_dragon_with(
        &mut self,
        id: i32,
        part: i32,
        eye: (f64, f64, f64),
        damage: f32,
        is_arrow: bool,
        is_explosion: bool,
        get: &impl Fn(BlockCoord) -> i32,
    ) -> bool {
        let Some(dragon) = self.dragon else {
            return false;
        };
        let reach_ok = is_explosion
            || if (1..=8).contains(&part) {
                let p = dragon.parts[(part - 1) as usize];
                hits_box(eye, (p.x, p.y, p.z), p.width * 0.5, p.height, DRAGON_REACH)
                    || hits_box(eye, (dragon.x, dragon.y, dragon.z), 8.0, 8.0, DRAGON_REACH)
            } else {
                hits_box(eye, (dragon.x, dragon.y, dragon.z), 8.0, 8.0, DRAGON_REACH)
            };
        if self.dying || dragon.health <= 0.0 || dragon.id != id || !reach_ok {
            return false;
        }
        // `AbstractDragonSittingPhase.onHurt`: sentado en la fuente, las flechas rebotan sin dañar.
        let sitting = matches!(self.phase, PHASE_SCANNING | PHASE_ROAR | PHASE_FLAMING);
        if sitting && is_arrow {
            return false;
        }
        // `EnderDragon.hurt`: cabeza (1) y cuello (2) reciben daño completo; el resto 1/4 + min(d, 1).
        let mut dealt = damage.max(0.0);
        if part != 0 && part != 1 && part != 2 {
            dealt = dealt / 4.0 + dealt.min(1.0);
        }
        if dealt < 0.01 {
            return false;
        }

        let (full, applied, invuln, last_hurt) = if dragon.invulnerable > 10 {
            if dealt <= dragon.last_hurt {
                return false;
            }
            (false, dealt - dragon.last_hurt, dragon.invulnerable, dealt)
        } else {
            (true, dealt, 20, dealt)
        };

        let before = dragon.health;
        let health = dragon.health - applied;
        if let Some(d) = self.dragon.as_mut() {
            d.health = health;
            d.invulnerable = invuln;
            d.last_hurt = last_hurt;
            if full {
                d.hurt_time = 10;
            }
            if !sitting && !is_explosion {
                let dx = d.x - eye.0;
                let dz = d.z - eye.2;
                let len = dx.hypot(dz).max(1e-6);
                d.vx = d.vx * 0.5 + (dx / len) * 0.4;
                d.vz = d.vz * 0.5 + (dz / len) * 0.4;
                d.vy += 0.4;
            }
        }
        if full {
            self.pending.hurt.push(id);
            self.pending
                .sounds
                .push(("minecraft:entity.ender_dragon.hurt", dragon.x, dragon.y, dragon.z));
        }
        if sitting {
            self.sitting_damage += before - health.max(0.0);
            if self.sitting_damage > 0.25 * DRAGON_HEALTH && health > 0.0 {
                self.sitting_damage = 0.0;
                self.set_phase(PHASE_TAKEOFF, None);
            }
        }
        self.clamp_dragon(get);
        if let Some(dragon) = self.dragon {
            self.pending.boss.push(EndBoss::Progress {
                entity_id: dragon.id,
                progress: (dragon.health / DRAGON_HEALTH).clamp(0.0, 1.0),
            });
        }
        true
    }

    fn crystal_index(&self, id: i32) -> Option<usize> {
        self.crystals.iter().position(|crystal| crystal.id == id)
    }

    fn destroy_crystal(&mut self, index: usize, get: &impl Fn(BlockCoord) -> i32) {
        if index >= self.crystals.len() || self.crystals[index].invulnerable {
            return;
        }
        let crystal = self.crystals.remove(index);
        if let Some(spike) = crystal.spike {
            self.mask &= !(1 << spike);
        }
        self.changed = true;
        self.pending.remove.push(crystal.id);
        self.pending
            .sounds
            .push(("minecraft:entity.generic.explode", crystal.x, crystal.y, crystal.z));
        self.blasts.push(Blast {
            x: crystal.x,
            y: crystal.y,
            z: crystal.z,
            radius: 6.0,
            amount: 10.0,
            kind: DamageKind::Explosion,
            message: "fue reventado por un cristal del End",
        });
        if self.respawn.is_some() && self.respawn_crystals.contains(&crystal.id) {
            self.abort_respawn(get);
            return;
        }
        // `EnderDragon.onCrystalDestroyed`: el cristal que curaba al dragón (≤32 bloques)
        // inflige 10 puntos de explosión y hace que el dragón cambie a strafe.
        let origin = BlockCoord::new(
            crystal.x.floor() as i32,
            crystal.y.floor() as i32,
            crystal.z.floor() as i32,
        );
        for dy in -1..=3 {
            for dz in -2..=2 {
                for dx in -2..=2 {
                    let cell = origin.offset((dx, dy, dz));
                    if block_state::is(get(cell), "iron_bars") {
                        self.pending.blocks.push((cell, 0));
                    }
                }
            }
        }
        let linked = self.nearest_crystal == Some(index);
        if let Some(n) = self.nearest_crystal.as_mut() {
            if *n == index {
                self.nearest_crystal = None;
            } else if *n > index {
                *n -= 1;
            }
        }
        if let Some(dragon) = self.dragon {
            let near = distance(dragon.x, dragon.y, dragon.z, crystal.x, crystal.y, crystal.z) <= 32.0;
            if linked || near {
                self.hurt_dragon_with(
                    dragon.id,
                    0,
                    (crystal.x, crystal.y, crystal.z),
                    10.0,
                    false,
                    true,
                    get,
                );
            }
            if !self.dying && self.phase == PHASE_HOLDING {
                self.set_phase(PHASE_STRAFE, None);
            }
        }
    }

    fn clamp_dragon(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        let Some(dragon) = self.dragon else {
            return;
        };
        if dragon.health <= 0.0 {
            let sitting = matches!(self.phase, PHASE_SCANNING | PHASE_ROAR | PHASE_FLAMING);
            self.dying = true;
            self.dying_ticks = 0;
            self.set_phase(PHASE_DYING, None);
            self.phase_changed = false;
            self.pending.data.push(EndData {
                entity_id: dragon.id,
                datum: EndDatum::Phase(i32::from(PHASE_DYING)),
            });
            let podium = dying_target(get);
            let dist2 = (podium.0 - dragon.x).powi(2)
                + (podium.1 - dragon.y).powi(2)
                + (podium.2 - dragon.z).powi(2);
            if let Some(dragon) = self.dragon.as_mut() {
                if !sitting && (100.0..=22500.0).contains(&dist2) {
                    dragon.health = 1.0;
                    self.aim = Some(podium);
                } else {
                    dragon.health = 0.0;
                }
            }
        }
    }

    fn tick_dying(&mut self, get: &impl Fn(BlockCoord) -> i32, events: &mut EndEvents) {
        let Some(mut dragon) = self.dragon else {
            self.dying = false;
            return;
        };
        if dragon.health > 0.0 {
            Self::record_history(&mut dragon);
            self.dragon = Some(dragon);
            let target = self.aim.unwrap_or_else(|| dying_target(get));
            self.aim = Some(target);
            self.glide(3.0);
            self.update_dragon_parts();
            self.check_walls(get, events);
            if let Some(moved) = self.dragon.as_mut() {
                let dist2 = (target.0 - moved.x).powi(2)
                    + (target.1 - moved.y).powi(2)
                    + (target.2 - moved.z).powi(2);
                if !(100.0..=22500.0).contains(&dist2) {
                    moved.health = 0.0;
                    moved.vx = 0.0;
                    moved.vy = 0.0;
                    moved.vz = 0.0;
                    self.dying_ticks = 0;
                }
            }
            return;
        }
        self.dying_ticks += 1;
        let t = self.dying_ticks;
        if t == 1 {
            events.global_level_events.push((
                1028,
                BlockCoord::new(
                    dragon.x.floor() as i32,
                    dragon.y.floor() as i32,
                    dragon.z.floor() as i32,
                ),
                0,
            ));
        }
        if (180..=200).contains(&t) {
            events.particles.push((
                crate::domain::combat::packets::PARTICLE_EXPLOSION_EMITTER,
                (dragon.x, dragon.y + 2.0, dragon.z),
                (4.0, 2.0, 4.0),
                0.0,
                1,
            ));
        }
        let total_xp = if self.previously_killed { 500 } else { 12_000 };
        if self.mob_drops && t > 150 && t % 5 == 0 {
            let chunk = (total_xp as f32 * 0.08) as i32;
            match &mut events.xp {
                Some(xp) => xp.3 += chunk,
                None => events.xp = Some((dragon.x, dragon.y, dragon.z, chunk)),
            }
        }
        dragon.vx = 0.0;
        dragon.vy = f64::from(0.1_f32);
        dragon.vz = 0.0;
        dragon.y += f64::from(0.1_f32);
        self.dragon = Some(dragon);
        self.update_dragon_parts();
        if t >= 200 {
            if self.mob_drops {
                let final_xp = (total_xp as f32 * 0.2) as i32;
                match &mut events.xp {
                    Some(xp) => xp.3 += final_xp,
                    None => events.xp = Some((dragon.x, dragon.y, dragon.z, final_xp)),
                }
            }
            self.die(get, events);
        }
    }

    fn die(&mut self, get: &impl Fn(BlockCoord) -> i32, events: &mut EndEvents) {
        let Some(dragon) = self.dragon.take() else {
            return;
        };
        self.dying = false;
        self.dying_ticks = 0;
        self.dead = true;
        self.changed = true;
        self.mask = 0;
        events.remove.push(dragon.id);
        events.boss.push(EndBoss::Remove { entity_id: dragon.id });
        for ball in self.fireballs.drain(..) {
            events.remove.push(ball.id);
        }
        for cloud in self.clouds.drain(..) {
            events.remove.push(cloud.id);
        }
        let had_exit = self.exit_built;
        self.open_exit(get, events);
        if had_exit && self.previously_killed && self.gateways < 20 {
            events.blocks.extend(self.place_next_shell());
        }
        self.previously_killed = true;
    }

    fn try_respawn(&mut self, get: &impl Fn(BlockCoord) -> i32, events: &mut EndEvents) {
        let Some(base) = fountain_base(get) else {
            return;
        };
        let center = BlockCoord::new(0, base, 0);
        let mut found = Vec::new();
        for (dx, dz) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
            let cell = center.offset((dx * 3, 1, dz * 3));
            let min_x = f64::from(cell.x);
            let min_y = f64::from(cell.y);
            let min_z = f64::from(cell.z);
            let hits: Vec<i32> = self
                .crystals
                .iter()
                .filter(|c| {
                    c.x + 1.0 > min_x
                        && c.x - 1.0 < min_x + 1.0
                        && c.y + 2.0 > min_y
                        && c.y < min_y + 1.0
                        && c.z + 1.0 > min_z
                        && c.z - 1.0 < min_z + 1.0
                })
                .map(|c| c.id)
                .collect();
            if hits.is_empty() {
                return;
            }
            found.extend(hits);
        }
        let end_stone = block_state::default_state("end_stone");
        for y in -1..=3 {
            for z in -3..=3 {
                for x in -3..=3 {
                    let cell = center.offset((x, y, z));
                    let state = get(cell);
                    if state == BEDROCK || state == end_portal::END_PORTAL {
                        events.blocks.push((cell, end_stone));
                    }
                }
            }
        }
        events.blocks.extend(end_portal::exit_fountain(center, false));
        self.exit_built = false;
        self.respawn = Some((RespawnStage::Start, 0));
        self.respawn_crystals = found;
        self.changed = true;
    }

    fn respawn_beams(&mut self, target: Option<BlockCoord>, events: &mut EndEvents) {
        for crystal in &mut self.crystals {
            if self.respawn_crystals.contains(&crystal.id) {
                crystal.beam = target;
                events.data.push(EndData {
                    entity_id: crystal.id,
                    datum: EndDatum::Crystal {
                        show_bottom: crystal.show_bottom,
                        beam: crystal.beam,
                    },
                });
            }
        }
    }

    fn reset_spike_crystals(&mut self, events: &mut EndEvents) {
        for crystal in &mut self.crystals {
            if crystal.spike.is_some() {
                crystal.invulnerable = false;
                crystal.beam = None;
                events.data.push(EndData {
                    entity_id: crystal.id,
                    datum: EndDatum::Crystal {
                        show_bottom: crystal.show_bottom,
                        beam: None,
                    },
                });
            }
        }
    }

    fn tick_respawn(
        &mut self,
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        let Some((stage, time)) = self.respawn else {
            return;
        };
        let alive = self
            .crystals
            .iter()
            .any(|c| self.respawn_crystals.contains(&c.id));
        if !alive {
            self.abort_respawn(get);
            return;
        }
        if let Some((_, timer)) = self.respawn.as_mut() {
            *timer += 1;
        }
        let center_beam = BlockCoord::new(0, 128, 0);
        let growl = |events: &mut EndEvents| {
            events.sounds.push(("minecraft:entity.ender_dragon.growl", 0.5, 128.5, 0.5));
        };
        match stage {
            RespawnStage::Start => {
                self.respawn_beams(Some(center_beam), events);
                self.respawn = Some((RespawnStage::Preparing, 0));
            }
            RespawnStage::Preparing => {
                if time < 100 {
                    if matches!(time, 0 | 50..=52) || time >= 95 {
                        growl(events);
                    }
                } else {
                    self.respawn = Some((RespawnStage::Pillars, 0));
                }
            }
            RespawnStage::Pillars => {
                let start = time % 40 == 0;
                let end = time % 40 == 39;
                if !(start || end) {
                    return;
                }
                let spikes = end_spikes(self.seed);
                let index = (time / 40) as usize;
                if let Some(&spike) = spikes.get(index) {
                    if start {
                        self.respawn_beams(
                            Some(BlockCoord::new(spike.x, spike.height + 1, spike.z)),
                            events,
                        );
                    } else {
                        self.rebuild_spike(index, spike, get, allocate, events);
                    }
                } else if start {
                    self.respawn = Some((RespawnStage::Summoning, 0));
                }
            }
            RespawnStage::Summoning => {
                if time >= 100 {
                    self.finish_respawn(get, allocate, events);
                } else if time == 0 {
                    self.respawn_beams(Some(center_beam), events);
                } else if time >= 80 || (1..5).contains(&time) {
                    growl(events);
                }
            }
        }
    }

    fn rebuild_spike(
        &mut self,
        index: usize,
        spike: crate::domain::worldgen::features_end::EndSpike,
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        let obsidian = block_state::default_state("obsidian");
        let bars = block_state::default_state("iron_bars");
        let min_y = 0;
        let r = spike.radius;
        for y in spike.height - 10..=spike.height + 10 {
            for z in spike.z - 10..=spike.z + 10 {
                for x in spike.x - 10..=spike.x + 10 {
                    let cell = BlockCoord::new(x, y, z);
                    if get(cell) != 0 {
                        events.blocks.push((cell, 0));
                    }
                }
            }
        }
        events.sounds.push((
            "minecraft:entity.generic.explode",
            f64::from(spike.x) + 0.5,
            f64::from(spike.height),
            f64::from(spike.z) + 0.5,
        ));
        self.blasts.push(Blast {
            x: f64::from(spike.x) + 0.5,
            y: f64::from(spike.height),
            z: f64::from(spike.z) + 0.5,
            radius: 5.0,
            amount: 8.0,
            kind: DamageKind::Explosion,
            message: "fue alcanzado por la regeneración de un pilar del End",
        });
        for z in spike.z - r..=spike.z + r {
            for y in min_y..=spike.height + 10 {
                for x in spike.x - r..=spike.x + r {
                    let (dx, dz) = (i64::from(x - spike.x), i64::from(z - spike.z));
                    let cell = BlockCoord::new(x, y, z);
                    if dx * dx + dz * dz <= i64::from(r * r + 1) && y < spike.height {
                        events.blocks.push((cell, obsidian));
                    } else if y > 65 {
                        events.blocks.push((cell, 0));
                    }
                }
            }
        }
        if spike.guarded {
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    for dy in 0..=3 {
                        let top = dy == 3;
                        if dx.abs() == 2 || dz.abs() == 2 || top {
                            let x_edge = dx.abs() == 2 || top;
                            let z_edge = dz.abs() == 2 || top;
                            let flag = |value: bool| if value { "true" } else { "false" };
                            let mut state = bars;
                            for (key, value) in [
                                ("north", x_edge && dz != -2),
                                ("south", x_edge && dz != 2),
                                ("west", z_edge && dx != -2),
                                ("east", z_edge && dx != 2),
                            ] {
                                state = block_state::with(state, key, flag(value));
                            }
                            events.blocks.push((
                                BlockCoord::new(spike.x + dx, spike.height + dy, spike.z + dz),
                                state,
                            ));
                        }
                    }
                }
            }
        }
        events
            .blocks
            .push((BlockCoord::new(spike.x, spike.height, spike.z), BEDROCK));
        events.blocks.push((
            BlockCoord::new(spike.x, spike.height + 1, spike.z),
            block_state::default_state("fire"),
        ));
        let (cx, cy, cz) = (
            f64::from(spike.x) + 0.5,
            f64::from(spike.height + 1),
            f64::from(spike.z) + 0.5,
        );
        self.crystals.retain(|c| {
            let keep = distance(c.x, c.y, c.z, cx, cy, cz) > 0.1;
            if !keep {
                events.remove.push(c.id);
            }
            keep
        });
        let crystal = Crystal {
            id: allocate(),
            x: cx,
            y: cy,
            z: cz,
            show_bottom: true,
            beam: Some(BlockCoord::new(0, 128, 0)),
            invulnerable: true,
            spike: Some(index),
        };
        self.mask |= 1 << index;
        self.push_crystal_spawn(crystal, events);
        self.crystals.push(crystal);
    }

    fn finish_respawn(
        &mut self,
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        self.respawn_beams(None, events);
        self.reset_spike_crystals(events);
        self.respawn = None;
        let ids = std::mem::take(&mut self.respawn_crystals);
        let mut kept = Vec::with_capacity(self.crystals.len());
        for crystal in std::mem::take(&mut self.crystals) {
            if ids.contains(&crystal.id) {
                events.remove.push(crystal.id);
                events
                    .sounds
                    .push(("minecraft:entity.generic.explode", crystal.x, crystal.y, crystal.z));
                self.blasts.push(Blast {
                    x: crystal.x,
                    y: crystal.y,
                    z: crystal.z,
                    radius: 6.0,
                    amount: 10.0,
                    kind: DamageKind::Explosion,
                    message: "fue reventado por un cristal del End",
                });
            } else {
                kept.push(crystal);
            }
        }
        self.crystals = kept;
        self.dead = false;
        self.appeared = true;
        self.changed = true;
        self.spawn_new_dragon(get, allocate, events);
    }

    fn abort_respawn(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        self.respawn = None;
        self.respawn_crystals.clear();
        let mut events = EndEvents::default();
        self.reset_spike_crystals(&mut events);
        if let Some(base) = fountain_base(get) {
            events
                .blocks
                .extend(end_portal::exit_fountain(BlockCoord::new(0, base, 0), true));
            self.exit_built = true;
        }
        absorb(&mut self.pending, events);
        self.changed = true;
    }

    fn flush_blasts(&mut self, players: &[EndPlayer], events: &mut EndEvents) {
        for blast in std::mem::take(&mut self.blasts) {
            for player in players {
                if distance(player.x, player.y, player.z, blast.x, blast.y, blast.z) <= blast.radius {
                    events.damage.push(EndHit {
                        player_id: player.id,
                        amount: blast.amount,
                        kind: blast.kind,
                        at: (blast.x, blast.y, blast.z),
                        message: blast.message,
                    });
                }
            }
        }
    }
}

fn dying_target(get: &impl Fn(BlockCoord) -> i32) -> (f64, f64, f64) {
    match fountain_base(get) {
        Some(base) => (0.5, f64::from(base + 4), 0.5),
        None => (0.5, 68.0, 0.5),
    }
}
