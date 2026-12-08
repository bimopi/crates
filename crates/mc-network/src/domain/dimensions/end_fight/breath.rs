// Bolas de fuego y la nube de aliento (`DragonFireball` y `AreaEffectCloud` de vanilla).

impl EndFight {
    fn shoot(&mut self, player: EndPlayer, allocate: &mut impl FnMut() -> i32, events: &mut EndEvents) {
        let Some(dragon) = self.dragon else {
            return;
        };
        let look = Self::dragon_head_look(&dragon, self.phase);
        let head = dragon.parts[0];
        let x = head.x + look.0;
        let y = head.y + 0.5 + 0.5;
        let z = head.z + look.2;
        let (dx, dy, dz) = (player.x - x, player.y + 0.5 - y, player.z - z);
        let length = (dx * dx + dy * dy + dz * dz).sqrt().max(1e-6);
        let (nx, ny, nz) = (dx / length, dy / length, dz / length);
        let ball = Fireball {
            id: allocate(),
            owner: dragon.id,
            x,
            y,
            z,
            vx: nx * 0.1,
            vy: ny * 0.1,
            vz: nz * 0.1,
            ax: nx * 0.1,
            ay: ny * 0.1,
            az: nz * 0.1,
            yaw: 0.0,
            pitch: 0.0,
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
            ball.vx = (ball.vx + ball.ax) * 0.95;
            ball.vy = (ball.vy + ball.ay) * 0.95;
            ball.vz = (ball.vz + ball.az) * 0.95;

            let from = (ball.x, ball.y, ball.z);
            let to = (ball.x + ball.vx, ball.y + ball.vy, ball.z + ball.vz);

            let mut hit_at: Option<(f64, f64, f64)> = None;
            let mut hit_player: Option<EndPlayer> = None;

            for step in 1..=4 {
                let t = f64::from(step) / 4.0;
                let px = from.0 + (to.0 - from.0) * t;
                let py = from.1 + (to.1 - from.1) * t;
                let pz = from.2 + (to.2 - from.2) * t;

                if let Some(player) = players.iter().copied().find(|p| {
                    px >= p.x - 0.8
                        && px <= p.x + 0.8
                        && py >= p.y - 0.3
                        && py <= p.y + 2.1
                        && pz >= p.z - 0.8
                        && pz <= p.z + 0.8
                }) {
                    hit_at = Some((px, py, pz));
                    hit_player = Some(player);
                    break;
                }

                let cell = BlockCoord::new(px.floor() as i32, py.floor() as i32, pz.floor() as i32);
                if heightmap::is_motion_blocking(get(cell)) {
                    hit_at = Some((px, py, pz));
                    break;
                }
            }

            if let Some(at) = hit_at {
                events.remove.push(ball.id);
                let burst = BlockCoord::new(at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32);
                events.level_events.push((2006, burst, -1));
                let origin = fireball_cloud_origin(at, hit_player, players);
                self.spawn_cloud(
                    origin.0,
                    origin.1,
                    origin.2,
                    3.0,
                    4.0 / 600.0,
                    20,
                    600,
                    6.0,
                    allocate,
                    events,
                );
                continue;
            }

            ball.x = to.0;
            ball.y = to.1;
            ball.z = to.2;
            if ball.y < -64.0 {
                events.remove.push(ball.id);
                continue;
            }
            rotate_towards_movement(&mut ball, 0.2);
            events.sync.push(fireball_body(ball));
            kept.push(ball);
        }
        self.fireballs = kept;
    }

    /// Nube de aliento (`DragonFireball.onHit` o `DragonFlamingPhase`).
    #[allow(clippy::too_many_arguments)]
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
    ) -> i32 {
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
            victims: Vec::new(),
        };
        events.spawn.push(cloud_body(&cloud));
        events.data.push(EndData {
            entity_id: cloud.id,
            datum: EndDatum::Cloud { radius, breath: true },
        });
        let id = cloud.id;
        self.clouds.push(cloud);
        id
    }

    fn step_clouds(&mut self, players: &[EndPlayer], events: &mut EndEvents) {
        let mut kept = Vec::new();
        for mut cloud in std::mem::take(&mut self.clouds) {
            cloud.age += 1;
            if cloud.age >= cloud.wait + cloud.life {
                events.remove.push(cloud.id);
                if self.flame_cloud_id == Some(cloud.id) {
                    self.flame_cloud_id = None;
                }
                continue;
            }
            if cloud.age >= cloud.wait {
                cloud.radius = (cloud.radius + cloud.grow).min(7.0);
                if (cloud.age - cloud.wait) % 5 == 0 {
                    cloud.victims.retain(|&(_, until)| until > cloud.age);
                    for player in players {
                        if cloud.victims.iter().any(|&(id, _)| id == player.id) {
                            continue;
                        }
                        let flat = distance(player.x, 0.0, player.z, cloud.x, 0.0, cloud.z);
                        let vertical = (player.y - cloud.y).abs();
                        if flat <= f64::from(cloud.radius) + 0.3 && vertical <= 2.5 {
                            cloud.victims.push((player.id, cloud.age + 20));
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
            if self.flame_cloud_id == Some(cloud.id) {
                self.flame_cloud_id = None;
            }
            self.pending.remove.push(cloud.id);
        } else {
            let cloud = &self.clouds[index];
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

/// `DragonFireball.onHit`: mueve el origen de la nube al jugador alcanzado o más cercano (< 16 m²).
fn fireball_cloud_origin(
    at: (f64, f64, f64),
    direct: Option<EndPlayer>,
    players: &[EndPlayer],
) -> (f64, f64, f64) {
    if let Some(p) = direct {
        return (p.x, p.y, p.z);
    }
    players
        .iter()
        .copied()
        .filter(|p| {
            (p.x - at.0).abs() <= 2.25
                && p.y + 1.8 >= at.1 - 1.0
                && p.y <= at.1 + 2.0
                && (p.z - at.2).abs() <= 2.25
                && (p.x - at.0).powi(2) + (p.y - at.1).powi(2) + (p.z - at.2).powi(2) < 16.0
        })
        .min_by(|a, b| {
            distance(a.x, a.y, a.z, at.0, at.1, at.2)
                .partial_cmp(&distance(b.x, b.y, b.z, at.0, at.1, at.2))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map_or(at, |p| (p.x, p.y, p.z))
}

fn rotate_towards_movement(ball: &mut Fireball, factor: f32) {
    let hor = ball.vx.hypot(ball.vz);
    if hor <= 1e-7 && ball.vy.abs() <= 1e-7 {
        return;
    }
    let target_yaw = (ball.vx.atan2(-ball.vz).to_degrees()) as f32;
    let target_pitch = (-(ball.vy.atan2(hor)).to_degrees()) as f32;
    ball.yaw = wrap_degrees(ball.yaw + wrap_degrees(target_yaw - ball.yaw) * factor);
    ball.pitch = wrap_degrees(ball.pitch + wrap_degrees(target_pitch - ball.pitch) * factor);
}
