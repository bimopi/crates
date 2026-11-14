impl WorldState {
    /// Criaturas vivas, en orden de aparición.
    pub fn mobs(&self) -> Vec<Mob> {
        self.mobs.clone()
    }

    /// Avanza un tic las criaturas: quita las que quedan lejos de todos los jugadores,
    /// intenta un spawn a distancia de uno de ellos y deja andar a las demás.
    /// `players` son las posiciones horizontales `(x, z)`; `allocate` da ids de entidad.
    pub fn step_mobs(&mut self, players: &[(f64, f64)], mut allocate: impl FnMut() -> i32) -> MobEvents {
        let mut events = MobEvents::default();
        let mut kept = Vec::with_capacity(self.mobs.len());
        for mob in std::mem::take(&mut self.mobs) {
            let near = players.iter().any(|&(px, pz)| {
                let (dx, dz) = (mob.x - px, mob.z - pz);
                dx * dx + dz * dz <= mobs::DESPAWN_DISTANCE * mobs::DESPAWN_DISTANCE
            });
            if near {
                kept.push(mob);
            } else {
                events.removed.push(mob.entity_id);
            }
        }
        self.mobs = kept;

        if !players.is_empty()
            && self.mobs.len() < mobs::MAX_MOBS
            && self.random_unit() < mobs::SPAWN_CHANCE
        {
            let (px, pz) = players[self.random_index(players.len())];
            let angle = self.random_unit() * std::f64::consts::TAU;
            let span = mobs::SPAWN_MAX_DISTANCE - mobs::SPAWN_MIN_DISTANCE;
            let distance = mobs::SPAWN_MIN_DISTANCE + self.random_unit() * span;
            let x = (px + angle.cos() * distance).floor() as i32;
            let z = (pz + angle.sin() * distance).floor() as i32;
            if let Some(y) = self.walkable_ground(x, z) {
                let kind = MobKind::ALL[self.random_index(MobKind::ALL.len())];
                let mob = Mob::new(allocate(), kind, f64::from(x) + 0.5, y, f64::from(z) + 0.5);
                self.mobs.push(mob);
                events.added.push(mob);
            }
        }

        for index in 0..self.mobs.len() {
            let mut mob = self.mobs[index];
            let moved = self.walk(&mut mob);
            self.mobs[index] = mob;
            if moved {
                events.moved.push(mob);
            }
        }
        events
    }

    /// Un tic de paseo: quieta, elige destino o da un paso. Devuelve si se movió.
    fn walk(&mut self, mob: &mut Mob) -> bool {
        if mob.idle_ticks > 0 {
            mob.idle_ticks -= 1;
            return false;
        }
        let Some((target_x, target_z)) = mob.target else {
            if self.random_unit() < mobs::WANDER_CHANCE {
                let dx = (self.random_unit() * 2.0 - 1.0) * mobs::WANDER_RADIUS;
                let dz = (self.random_unit() * 2.0 - 1.0) * mobs::WANDER_RADIUS;
                mob.target = Some((mob.x + dx, mob.z + dz));
            }
            return false;
        };
        let (dx, dz) = (target_x - mob.x, target_z - mob.z);
        let distance = dx.hypot(dz);
        let arrived = distance <= mobs::WALK_SPEED;
        let step = distance.min(mobs::WALK_SPEED);
        let (next_x, next_z) = if distance > 0.0 {
            (mob.x + dx / distance * step, mob.z + dz / distance * step)
        } else {
            (mob.x, mob.z)
        };
        match self.walkable_ground(next_x.floor() as i32, next_z.floor() as i32) {
            Some(next_y) if (next_y - mob.y).abs() <= 1.0 => {
                if distance > 0.0 {
                    mob.yaw = (-dx).atan2(dz).to_degrees() as f32;
                }
                mob.x = next_x;
                mob.z = next_z;
                mob.y = next_y;
                if arrived {
                    mob.target = None;
                    let span = mobs::IDLE_MAX_TICKS - mobs::IDLE_MIN_TICKS;
                    mob.idle_ticks = mobs::IDLE_MIN_TICKS + (self.random_unit() * f64::from(span)) as u32;
                }
                true
            }
            _ => {
                mob.target = None;
                mob.idle_ticks = mobs::BLOCKED_PAUSE_TICKS;
                false
            }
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

#[cfg(test)]
mod creature_tests {
    use super::*;
    use crate::domain::terrain::Biome;

    #[test]
    fn mobs_appear_on_grass_near_a_player_and_leave_when_it_goes_away() {
        let mut world = WorldState::default();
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
            assert_eq!(column.biome, Biome::Plains);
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
    #[ignore]
    fn a_tick_with_a_full_load_of_mobs_is_cheap() {
        let mut world = WorldState::default();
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
        let mut world = WorldState::default();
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
            assert_eq!(column.biome, Biome::Plains);
            assert_eq!(mob.y, terrain::standing_y(column));
        }
    }
}
