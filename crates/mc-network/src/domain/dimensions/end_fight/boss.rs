// Movimiento del dragón, cristales, aliento y bolas de fuego.

impl EndFight {
    fn spawn_boss(
        &mut self,
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        let (x, y, z) = perch_at(get);
        let dragon = Dragon {
            id: allocate(),
            x,
            y,
            z,
            yaw: 0.0,
            health: DRAGON_HEALTH,
        };
        events.spawn.push(dragon_body(dragon));
        events.sounds.push(("minecraft:entity.ender_dragon.growl", x, y, z));
        self.dragon = Some(dragon);
        for (index, spike) in end_spikes(self.seed).into_iter().enumerate() {
            if self.mask & (1 << index) == 0 {
                continue;
            }
            let crystal = Crystal {
                id: allocate(),
                x: f64::from(spike.x) + 0.5,
                y: f64::from(spike.height + 1),
                z: f64::from(spike.z) + 0.5,
            };
            let cell = BlockCoord::new(spike.x, spike.height + 1, spike.z);
            if block_state::is(get(cell), "fire") {
                events.blocks.push((cell, 0));
            }
            events.spawn.push(crystal_body(crystal));
            self.crystals[index] = Some(crystal);
        }
    }

    fn move_dragon(&mut self, players: &[EndPlayer], get: &impl Fn(BlockCoord) -> i32) {
        let Some(dragon) = self.dragon else {
            return;
        };
        let perched = self.clock % 600 < 80;
        let (x, y, z, yaw) = if perched {
            let (x, y, z) = perch_at(get);
            (x, y, z, dragon.yaw)
        } else if self.clock % 240 < 40 {
            match nearest(players, dragon.x, dragon.y, dragon.z) {
                Some(player) => {
                    let x = dragon.x + (player.x - dragon.x) * 0.2;
                    let y = dragon.y + (player.y + 4.0 - dragon.y) * 0.2;
                    let z = dragon.z + (player.z - dragon.z) * 0.2;
                    (x, y, z, ai::yaw_towards(player.x - x, player.z - z))
                }
                None => circle_pose(self.angle),
            }
        } else {
            self.angle += 0.035;
            circle_pose(self.angle)
        };
        if let Some(dragon) = self.dragon.as_mut() {
            dragon.x = x;
            dragon.y = y;
            dragon.z = z;
            dragon.yaw = yaw;
        }
    }

    fn heal(&mut self) {
        if self.clock % 20 != 0 || self.mask == 0 {
            return;
        }
        if let Some(dragon) = self.dragon.as_mut() {
            if dragon.health < DRAGON_HEALTH {
                dragon.health = (dragon.health + 1.0).min(DRAGON_HEALTH);
            }
        }
    }

    fn breath(&mut self, players: &[EndPlayer], events: &mut EndEvents) {
        if self.clock % 600 >= 80 || self.clock % 10 != 0 {
            return;
        }
        let Some(dragon) = self.dragon else {
            return;
        };
        for player in players {
            let (dx, dy, dz) = (player.x - dragon.x, player.y - dragon.y, player.z - dragon.z);
            if dx * dx + dy * dy + dz * dz < 64.0 {
                events.damage.push(EndHit {
                    player_id: player.id,
                    amount: 4.0,
                    kind: DamageKind::IndirectMagic,
                    at: (dragon.x, dragon.y, dragon.z),
                    message: "fue abrasado por el aliento del dragón",
                });
            }
        }
    }

    fn shoot(
        &mut self,
        players: &[EndPlayer],
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        if self.clock % 40 != 0 || self.clock % 600 < 80 {
            return;
        }
        let Some(dragon) = self.dragon else {
            return;
        };
        let Some(player) = nearest(players, dragon.x, dragon.y, dragon.z) else {
            return;
        };
        let (dx, dy, dz) = (player.x - dragon.x, player.y + 1.0 - dragon.y, player.z - dragon.z);
        let length = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
        let ball = Fireball {
            id: allocate(),
            x: dragon.x,
            y: dragon.y,
            z: dragon.z,
            vx: dx / length * 0.8,
            vy: dy / length * 0.8,
            vz: dz / length * 0.8,
            age: 0,
        };
        events.spawn.push(fireball_body(ball));
        events.sounds.push(("minecraft:entity.ender_dragon.shoot", dragon.x, dragon.y, dragon.z));
        self.fireballs.push(ball);
    }

    fn step_fireballs(
        &mut self,
        players: &[EndPlayer],
        get: &impl Fn(BlockCoord) -> i32,
        events: &mut EndEvents,
    ) {
        let mut kept = Vec::new();
        for mut ball in std::mem::take(&mut self.fireballs) {
            ball.x += ball.vx;
            ball.y += ball.vy;
            ball.z += ball.vz;
            ball.age += 1;
            let cell = BlockCoord::new(ball.x.floor() as i32, ball.y.floor() as i32, ball.z.floor() as i32);
            let blocked = heightmap::is_motion_blocking(get(cell));
            let struck = players
                .iter()
                .any(|player| distance(player.x, player.y, player.z, ball.x, ball.y, ball.z) < 2.0);
            let crystal = self.crystal_near(ball.x, ball.y, ball.z, 2.5);
            if blocked || struck || crystal.is_some() || ball.age > 200 {
                events.remove.push(ball.id);
                events.sounds.push(("minecraft:entity.generic.explode", ball.x, ball.y, ball.z));
                for player in players {
                    if distance(player.x, player.y, player.z, ball.x, ball.y, ball.z) < 3.0 {
                        events.damage.push(EndHit {
                            player_id: player.id,
                            amount: 6.0,
                            kind: DamageKind::Explosion,
                            at: (ball.x, ball.y, ball.z),
                            message: "fue alcanzado por una bola de fuego del dragón",
                        });
                    }
                }
                if let Some(index) = crystal {
                    self.destroy_crystal(index, get);
                }
                continue;
            }
            events.sync.push(fireball_body(ball));
            kept.push(ball);
        }
        self.fireballs = kept;
    }

    fn crystal_index(&self, id: i32) -> Option<usize> {
        self.crystals
            .iter()
            .position(|crystal| crystal.is_some_and(|crystal| crystal.id == id))
    }

    fn crystal_near(&self, x: f64, y: f64, z: f64, reach: f64) -> Option<usize> {
        self.crystals.iter().position(|crystal| {
            crystal.is_some_and(|crystal| distance(x, y, z, crystal.x, crystal.y, crystal.z) < reach)
        })
    }

    fn destroy_crystal(&mut self, index: usize, get: &impl Fn(BlockCoord) -> i32) {
        let Some(crystal) = self.crystals[index].take() else {
            return;
        };
        self.mask &= !(1 << index);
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
        let origin = BlockCoord::new(
            crystal.x.floor() as i32,
            crystal.y.floor() as i32,
            crystal.z.floor() as i32,
        );
        for dy in -4..=4 {
            for dz in -4..=4 {
                for dx in -4..=4 {
                    let cell = origin.offset((dx, dy, dz));
                    if block_state::is(get(cell), "iron_bars") {
                        self.pending.blocks.push((cell, 0));
                    }
                }
            }
        }
    }

    fn clamp_dragon(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        let alive = self.mask != 0;
        let Some(dragon) = self.dragon else {
            return;
        };
        if alive {
            if dragon.health < 1.0 {
                if let Some(dragon) = self.dragon.as_mut() {
                    dragon.health = 1.0;
                }
            }
            return;
        }
        if dragon.health <= 0.0 {
            self.die(get);
        }
    }

    fn die(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        let Some(dragon) = self.dragon.take() else {
            return;
        };
        self.dead = true;
        self.changed = true;
        self.mask = 0;
        self.pending.remove.push(dragon.id);
        for ball in self.fireballs.drain(..) {
            self.pending.remove.push(ball.id);
        }
        self.pending.sounds.push((
            "minecraft:entity.ender_dragon.death",
            dragon.x,
            dragon.y,
            dragon.z,
        ));
        self.pending.xp = Some((dragon.x, dragon.y, dragon.z, 12_000));
        let mut exit = EndEvents::default();
        self.open_exit(get, &mut exit);
        absorb(&mut self.pending, exit);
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
