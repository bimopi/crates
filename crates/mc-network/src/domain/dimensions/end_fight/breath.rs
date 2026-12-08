// Bolas de fuego y la nube de aliento que dejan al chocar. No rompen cristales.

impl EndFight {
    fn shoot(&mut self, player: EndPlayer, allocate: &mut impl FnMut() -> i32, events: &mut EndEvents) {
        let Some(dragon) = self.dragon else {
            return;
        };
        let yaw = f64::from(dragon.yaw).to_radians();
        let x = dragon.x + yaw.sin() * 6.0;
        let y = dragon.y + 3.0;
        let z = dragon.z - yaw.cos() * 6.0;
        let (dx, dy, dz) = (player.x - x, player.y + 1.0 - y, player.z - z);
        let length = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
        let ball = Fireball {
            id: allocate(),
            x,
            y,
            z,
            vx: dx / length * 0.1,
            vy: dy / length * 0.1,
            vz: dz / length * 0.1,
            age: 0,
        };
        events.spawn.push(fireball_body(ball));
        events.sounds.push(("minecraft:entity.ender_dragon.shoot", x, y, z));
        self.fireballs.push(ball);
    }

    fn step_fireballs(
        &mut self,
        players: &[EndPlayer],
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        let mut kept = Vec::new();
        for mut ball in std::mem::take(&mut self.fireballs) {
            let speed = (ball.vx * ball.vx + ball.vy * ball.vy + ball.vz * ball.vz).sqrt().max(0.001);
            ball.vx = (ball.vx + ball.vx / speed * 0.1) * 0.95;
            ball.vy = (ball.vy + ball.vy / speed * 0.1) * 0.95;
            ball.vz = (ball.vz + ball.vz / speed * 0.1) * 0.95;
            let capped = (ball.vx * ball.vx + ball.vy * ball.vy + ball.vz * ball.vz).sqrt();
            if capped > 1.6 {
                let scale = 1.6 / capped;
                ball.vx *= scale;
                ball.vy *= scale;
                ball.vz *= scale;
            }
            ball.x += ball.vx;
            ball.y += ball.vy;
            ball.z += ball.vz;
            ball.age += 1;
            let cell = BlockCoord::new(ball.x.floor() as i32, ball.y.floor() as i32, ball.z.floor() as i32);
            let blocked = heightmap::is_motion_blocking(get(cell));
            let struck = players
                .iter()
                .find(|player| distance(player.x, player.y + 0.9, player.z, ball.x, ball.y, ball.z) < 2.0);
            if blocked || struck.is_some() || ball.age > 200 {
                events.remove.push(ball.id);
                let (x, y, z) = struck.map_or((ball.x, ball.y, ball.z), |player| (player.x, player.y, player.z));
                self.spawn_cloud(x, y, z, 3.0, 4.0 / 600.0, 20, 600, 6.0, allocate, events);
                continue;
            }
            events.sync.push(fireball_body(ball));
            kept.push(ball);
        }
        self.fireballs = kept;
    }

    /// Nube como `DragonFireball.onHit`: radio 3 que crece hasta 7 en 600 tics.
    fn spawn_cloud(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        radius: f32,
        grow: f32,
        wait: i32,
        life: i32,
        amount: f32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        let cloud = Cloud {
            id: allocate(),
            x,
            y,
            z,
            radius,
            grow,
            age: 0,
            wait,
            life,
            amount,
            next_hurt: wait,
        };
        events.spawn.push(cloud_body(cloud));
        events.data.push(EndData {
            entity_id: cloud.id,
            datum: EndDatum::Cloud { radius, breath: true },
        });
        events.sounds.push(("minecraft:entity.generic.explode", x, y, z));
        self.clouds.push(cloud);
    }

    fn step_clouds(&mut self, players: &[EndPlayer], events: &mut EndEvents) {
        let mut kept = Vec::new();
        for mut cloud in std::mem::take(&mut self.clouds) {
            cloud.age += 1;
            if cloud.age >= cloud.wait + cloud.life {
                events.remove.push(cloud.id);
                continue;
            }
            if cloud.age >= cloud.wait {
                cloud.radius = (cloud.radius + cloud.grow).min(7.0);
            }
            if cloud.age >= cloud.next_hurt {
                cloud.next_hurt += 20;
                for player in players {
                    let flat = distance(player.x, 0.0, player.z, cloud.x, 0.0, cloud.z);
                    let vertical = (player.y - cloud.y).abs();
                    if flat <= f64::from(cloud.radius) && vertical <= 2.5 {
                        events.damage.push(EndHit {
                            player_id: player.id,
                            amount: cloud.amount,
                            kind: DamageKind::DragonBreath,
                            at: (cloud.x, cloud.y, cloud.z),
                            message: "fue abrasado por el aliento del dragón",
                        });
                    }
                }
            }
            if cloud.age % 10 == 0 {
                events.data.push(EndData {
                    entity_id: cloud.id,
                    datum: EndDatum::Cloud {
                        radius: cloud.radius,
                        breath: false,
                    },
                });
            }
            kept.push(cloud);
        }
        self.clouds = kept;
    }

    /// Recoge aliento del dragón con un frasco de cristal cerca de una nube activa.
    pub fn collect_breath(&mut self, x: f64, y: f64, z: f64) -> Option<(f64, f64, f64)> {
        let min_x = x - 2.3;
        let max_x = x + 2.3;
        let min_y = y - 2.0;
        let max_y = y + 3.8;
        let min_z = z - 2.3;
        let max_z = z + 2.3;
        let index = self.clouds.iter().position(|cloud| {
            let r = f64::from(cloud.radius);
            cloud.x + r >= min_x
                && cloud.x - r <= max_x
                && cloud.y + 0.5 >= min_y
                && cloud.y <= max_y
                && cloud.z + r >= min_z
                && cloud.z - r <= max_z
        })?;
        let at = (self.clouds[index].x, self.clouds[index].y, self.clouds[index].z);
        self.clouds[index].radius = (self.clouds[index].radius - 0.5).max(0.0);
        if self.clouds[index].radius <= 0.0 {
            let cloud = self.clouds.remove(index);
            self.pending.remove.push(cloud.id);
        } else {
            let cloud = self.clouds[index];
            self.pending.data.push(EndData {
                entity_id: cloud.id,
                datum: EndDatum::Cloud {
                    radius: cloud.radius,
                    breath: false,
                },
            });
        }
        Some(at)
    }
}
