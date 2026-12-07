// Movimiento del dragón, cristales, aliento y bolas de fuego.

impl EndFight {
    fn spawn_boss(
        &mut self,
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        let (x, y, z) = perch_at(get);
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
        };
        events.spawn.push(dragon_body(dragon));
        events.boss.push(EndBoss::Add {
            entity_id: dragon.id,
            progress: 1.0,
        });
        events.data.push(EndData {
            entity_id: dragon.id,
            datum: EndDatum::Phase(0),
        });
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

    fn heal(&mut self, events: &mut EndEvents) {
        // `EnderDragon.checkCrystals`: +1 cada 10 tics solo si hay un cristal vivo a ≤32 bloques.
        if self.clock % 10 != 0 || self.mask == 0 {
            return;
        }
        let Some(dragon) = self.dragon.as_mut() else {
            return;
        };
        if dragon.health >= DRAGON_HEALTH {
            return;
        }
        let near_crystal = self.crystals.iter().flatten().any(|crystal| {
            distance(dragon.x, dragon.y, dragon.z, crystal.x, crystal.y, crystal.z) <= 32.0
        });
        if !near_crystal {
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
        let Some(dragon) = self.dragon else {
            return false;
        };
        if dragon.id != id || !hits_box(eye, (dragon.x, dragon.y, dragon.z), 8.0, 8.0, DRAGON_REACH) {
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
        let health = dragon.health - dealt;
        if let Some(dragon) = self.dragon.as_mut() {
            dragon.health = health;
        }
        self.pending.hurt.push(id);
        self.pending.sounds.push(("minecraft:entity.ender_dragon.hurt", dragon.x, dragon.y, dragon.z));
        self.clamp_dragon(get);
        if let Some(dragon) = self.dragon {
            self.pending.boss.push(EndBoss::Progress {
                entity_id: dragon.id,
                progress: dragon.health / DRAGON_HEALTH,
            });
        }
        true
    }

    fn crystal_index(&self, id: i32) -> Option<usize> {
        self.crystals
            .iter()
            .position(|crystal| crystal.is_some_and(|crystal| crystal.id == id))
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
        // `EnderDragon.onCrystalDestroyed`: destruir un cristal que cura al dragón (≤32 bloques)
        // le inflige 10 puntos de daño de explosión.
        if let Some(dragon) = self.dragon {
            if distance(dragon.x, dragon.y, dragon.z, crystal.x, crystal.y, crystal.z) <= 32.0 {
                self.hurt_dragon(dragon.id, 1, (dragon.x, dragon.y, dragon.z), 10.0, false, get);
            }
        }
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
        // `EnderDragon.java`: el dragón muere al llegar a 0 de vida aunque queden cristales vivos.
        let Some(dragon) = self.dragon else {
            return;
        };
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
        self.pending.boss.push(EndBoss::Remove { entity_id: dragon.id });
        for ball in self.fireballs.drain(..) {
            self.pending.remove.push(ball.id);
        }
        for cloud in self.clouds.drain(..) {
            self.pending.remove.push(cloud.id);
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
