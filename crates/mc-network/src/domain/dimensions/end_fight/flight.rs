// Vuelo del dragón como `EnderDragon` y sus fases: acelera hacia un nodo, no salta.
// El anillo exterior (radio 60) es el de los cristales; el interior se usa al caer.

const PHASE_HOLDING: u8 = 0;
const PHASE_STRAFE: u8 = 1;
const PHASE_APPROACH: u8 = 2;
const PHASE_LANDING: u8 = 3;
const PHASE_TAKEOFF: u8 = 4;
const PHASE_FLAMING: u8 = 5;
const PHASE_SCANNING: u8 = 6;
const PHASE_ROAR: u8 = 7;
const PHASE_CHARGE: u8 = 8;
const PHASE_DYING: u8 = 9;
#[allow(dead_code)]
const PHASE_HOVER: u8 = 10;

impl EndFight {
    fn fly(
        &mut self,
        players: &[EndPlayer],
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        if self.dragon.is_none() {
            return;
        }
        self.phase_time = self.phase_time.saturating_add(1);
        match self.phase {
            PHASE_STRAFE => self.tick_strafe(players, allocate, events),
            PHASE_APPROACH => self.tick_approach(get),
            PHASE_LANDING => self.tick_landing(get),
            PHASE_TAKEOFF => self.tick_takeoff(get),
            PHASE_ROAR => self.tick_roar(),
            PHASE_FLAMING => self.tick_flaming(get, allocate, events),
            PHASE_SCANNING => self.tick_scanning(players),
            PHASE_CHARGE => self.tick_charge(),
            _ => self.tick_holding(players, get),
        }
        let sitting = matches!(self.phase, PHASE_SCANNING | PHASE_ROAR | PHASE_FLAMING);
        if sitting {
            self.sit(get);
        } else {
            // `getFlySpeed` solo limita la subida. La horizontal sale de `moveRelative(0.06)`.
            let fly_speed = if self.phase == PHASE_CHARGE {
                3.0
            } else if self.phase == PHASE_LANDING {
                1.5
            } else {
                0.6
            };
            self.glide(fly_speed);
        }
        self.step_fireballs(players, get, allocate, events);
        self.touch(players, events);
        self.check_walls(get, events);
        if self.phase_changed {
            self.phase_changed = false;
            if let Some(dragon) = self.dragon {
                events.data.push(EndData {
                    entity_id: dragon.id,
                    datum: EndDatum::Phase(i32::from(self.phase)),
                });
            }
        }
    }

    fn set_phase(&mut self, phase: u8) {
        if self.phase == phase {
            return;
        }
        self.phase = phase;
        self.phase_time = 0;
        self.phase_changed = true;
        if phase == PHASE_STRAFE {
            self.charge = 0;
        }
        if phase == PHASE_FLAMING {
            self.flame_count += 1;
        }
        if phase == PHASE_TAKEOFF || phase == PHASE_HOLDING {
            self.flame_count = if phase == PHASE_TAKEOFF { 0 } else { self.flame_count };
            self.aim = None;
        }
        if matches!(phase, PHASE_SCANNING | PHASE_ROAR | PHASE_FLAMING) {
            self.sitting_damage = 0.0;
        }
    }

    fn tick_holding(&mut self, players: &[EndPlayer], get: &impl Fn(BlockCoord) -> i32) {
        let arrived = self.aim.is_some_and(|aim| self.distance_to(aim) < 10.0);
        if self.aim.is_some() && !arrived {
            return;
        }
        let crystals = self.crystals_alive() as i32;
        if self.roll(crystals + 3) == 0 {
            self.set_phase(PHASE_APPROACH);
            return;
        }
        if let Some(player) = self.nearest_player(players) {
            let perch = perch_at(get);
            let away = distance(player.x, player.y, player.z, perch.0, perch.1, perch.2) / 512.0;
            if self.roll(away as i32 + 2) == 0 || self.roll(crystals + 2) == 0 {
                self.set_phase(PHASE_STRAFE);
                self.aim_at_player(player);
                return;
            }
        }
        self.advance_node(get);
    }

    fn tick_strafe(&mut self, players: &[EndPlayer], allocate: &mut impl FnMut() -> i32, events: &mut EndEvents) {
        let Some(player) = self.nearest_player(players) else {
            self.set_phase(PHASE_HOLDING);
            return;
        };
        self.aim_at_player(player);
        let Some(dragon) = self.dragon else {
            return;
        };
        let gap = distance(player.x, player.y, player.z, dragon.x, dragon.y, dragon.z);
        if gap < 64.0 {
            self.charge += 1;
            if self.charge >= 5 && self.facing(player.x - dragon.x, player.z - dragon.z) {
                self.shoot(player, allocate, events);
                self.set_phase(PHASE_HOLDING);
            }
        } else if self.charge > 0 {
            self.charge -= 1;
        }
    }

    fn tick_approach(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        let perch = perch_at(get);
        let Some(dragon) = self.dragon else {
            return;
        };
        let flat = distance(dragon.x, 0.0, dragon.z, perch.0, 0.0, perch.2);
        if flat < 12.0 {
            self.set_phase(PHASE_LANDING);
            self.aim = Some(perch);
            return;
        }
        if self.aim.is_none() || self.distance_to(self.aim.unwrap_or(perch)) < 10.0 {
            self.aim = Some((perch.0, perch.1 + 16.0, perch.2));
        }
    }

    fn tick_landing(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        let perch = perch_at(get);
        self.aim = Some(perch);
        if self.distance_to(perch) < 2.5 {
            self.set_phase(PHASE_SCANNING);
        }
    }

    fn tick_takeoff(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        if self.aim.is_none() {
            self.advance_node(get);
        }
        if self.phase_time > 20 && self.distance_to(perch_at(get)) > 12.0 {
            self.set_phase(PHASE_HOLDING);
        }
    }

    fn tick_roar(&mut self) {
        if self.phase_time >= 40 {
            self.set_phase(PHASE_FLAMING);
        }
    }

    fn tick_flaming(
        &mut self,
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        if self.phase_time == 10 {
            let perch = perch_at(get);
            let Some(dragon) = self.dragon else {
                return;
            };
            let yaw = f64::from(dragon.yaw).to_radians();
            self.spawn_cloud(
                perch.0 + yaw.sin() * 2.5,
                perch.1,
                perch.2 - yaw.cos() * 2.5,
                5.0,
                0.0,
                20,
                200,
                3.0,
                allocate,
                events,
            );
        }
        if self.phase_time >= 200 {
            if self.flame_count >= 4 {
                self.set_phase(PHASE_TAKEOFF);
            } else {
                self.set_phase(PHASE_SCANNING);
            }
        }
    }

    fn tick_scanning(&mut self, players: &[EndPlayer]) {
        let Some(dragon) = self.dragon else {
            return;
        };
        let close = players.iter().find(|player| {
            (player.y - dragon.y).abs() <= 10.0
                && distance(player.x, 0.0, player.z, dragon.x, 0.0, dragon.z) <= 20.0
        });
        if close.is_some() {
            if self.phase_time > 25 {
                self.set_phase(PHASE_ROAR);
            }
            return;
        }
        if self.phase_time >= 100 {
            if let Some(player) = players.iter().find(|player| {
                distance(player.x, player.y, player.z, dragon.x, dragon.y, dragon.z) <= 150.0
            }) {
                self.aim = Some((player.x, player.y, player.z));
                self.set_phase(PHASE_CHARGE);
            } else {
                self.set_phase(PHASE_TAKEOFF);
            }
        }
    }

    fn tick_charge(&mut self) {
        let done = self.aim.is_none_or(|aim| self.distance_to(aim) < 10.0) || self.phase_time > 80;
        if done {
            self.set_phase(PHASE_HOLDING);
        }
    }

    fn advance_node(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        let start = if self.mask == 0 { 12 } else { 0 };
        let local = (self.node - start).rem_euclid(12);
        let mut next = if self.clockwise { local + 1 } else { local - 1 };
        if self.roll(8) == 0 {
            self.clockwise = !self.clockwise;
            next += 6;
        }
        self.node = start + next.rem_euclid(12);
        let (x, y, z) = self.node_at(self.node, get);
        self.aim = Some((x, y + f64::from(self.roll(20)), z));
    }

    fn aim_at_player(&mut self, player: EndPlayer) {
        let Some(dragon) = self.dragon else {
            return;
        };
        let flat = distance(player.x, 0.0, player.z, dragon.x, 0.0, dragon.z);
        let lift = (0.4 + flat / 80.0 - 1.0).clamp(-2.0, 10.0);
        self.aim = Some((player.x, player.y + lift, player.z));
    }

    fn sit(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        let perch = perch_at(get);
        if self.distance_to(perch) > 3.0 {
            self.aim = Some(perch);
            self.glide(0.6);
            return;
        }
        let Some(dragon) = self.dragon.as_mut() else {
            return;
        };
        dragon.vx *= 0.4;
        dragon.vy *= 0.4;
        dragon.vz *= 0.4;
        let (dx, dy, dz) = (perch.0 - dragon.x, perch.1 - dragon.y, perch.2 - dragon.z);
        let gap = (dx * dx + dy * dy + dz * dz).sqrt();
        if gap > 0.05 {
            let step = gap.min(0.25) / gap;
            dragon.x += dx * step;
            dragon.y += dy * step;
            dragon.z += dz * step;
        }
    }

    /// `EnderDragon.aiStep`: el morro queda en `(sin yaw, -cos yaw)` y el empuje va para allá.
    fn glide(&mut self, fly_speed: f64) {
        let Some(aim) = self.aim else {
            if let Some(dragon) = self.dragon.as_mut() {
                dragon.vx *= 0.91;
                dragon.vy *= 0.91;
                dragon.vz *= 0.91;
                dragon.x += dragon.vx;
                dragon.y += dragon.vy;
                dragon.z += dragon.vz;
            }
            return;
        };
        let Some(dragon) = self.dragon.as_mut() else {
            return;
        };
        let (dx, dy, dz) = (aim.0 - dragon.x, aim.1 - dragon.y, aim.2 - dragon.z);
        let flat = dx.hypot(dz).max(0.001);
        let turn = wrap_degrees(dragon_yaw(dx, dz) - dragon.yaw).clamp(-50.0, 50.0);
        let rot_speed = (dragon.vx.hypot(dragon.vz) + 1.0) as f32;
        let turn_speed = if self.phase == PHASE_LANDING || self.phase == PHASE_DYING {
            rot_speed.min(40.0) / rot_speed
        } else {
            0.7 / rot_speed.min(40.0) / rot_speed
        };
        dragon.yaw_rate = dragon.yaw_rate * 0.8 + turn * turn_speed;
        dragon.yaw = wrap_degrees(dragon.yaw + dragon.yaw_rate * 0.1);
        let yaw = f64::from(dragon.yaw).to_radians();
        let (dir_x, dir_z) = (yaw.sin(), -yaw.cos());
        let dot = (dir_x * dx + dir_z * dz) / flat;
        let span = 2.0 / (dx * dx + dy * dy + dz * dz + 1.0);
        let accel = 0.06 * (dot.max(0.0) * span + (1.0 - span));
        dragon.vx += dir_x * accel;
        dragon.vz += dir_z * accel;
        dragon.vy += (dy / flat).clamp(-fly_speed, fly_speed) * 0.01;
        let along = {
            let speed = dragon.vx.hypot(dragon.vz).max(0.001);
            (dragon.vx / speed) * dir_x + (dragon.vz / speed) * dir_z
        };
        let slide = 0.8 + 0.15 * (along + 1.0) / 2.0;
        let wall_scale = if self.in_wall { 0.8 } else { 1.0 };
        dragon.vx *= slide;
        dragon.vy *= 0.91;
        dragon.vz *= slide;
        dragon.x += dragon.vx * wall_scale;
        dragon.y += dragon.vy * wall_scale;
        dragon.z += dragon.vz * wall_scale;
    }

    fn check_walls(&mut self, get: &impl Fn(BlockCoord) -> i32, events: &mut EndEvents) {
        let Some(dragon) = self.dragon else {
            return;
        };
        let yaw = f64::from(dragon.yaw).to_radians();
        let (sin, cos) = (yaw.sin(), yaw.cos());
        let boxes = [
            // Cabeza, cuello y cuerpo.
            (dragon.x + sin * 6.5, dragon.y, dragon.z - cos * 6.5, 1.5, 2.0),
            (dragon.x + sin * 5.5, dragon.y, dragon.z - cos * 5.5, 1.5, 2.0),
            (dragon.x + sin * 0.5, dragon.y, dragon.z - cos * 0.5, 2.5, 4.0),
        ];
        let mut in_wall = false;
        let mut broke = false;
        for (cx, cy, cz, half, height) in boxes {
            let min_x = (cx - half).floor() as i32;
            let max_x = (cx + half).floor() as i32;
            let min_y = cy.floor() as i32;
            let max_y = (cy + height).floor() as i32;
            let min_z = (cz - half).floor() as i32;
            let max_z = (cz + half).floor() as i32;
            for y in min_y..=max_y {
                for z in min_z..=max_z {
                    for x in min_x..=max_x {
                        let cell = BlockCoord::new(x, y, z);
                        let state = get(cell);
                        if state == 0 || is_dragon_transparent(state) {
                            continue;
                        }
                        if is_dragon_immune(state) || !self.mob_griefing {
                            in_wall = true;
                        } else {
                            events.blocks.push((cell, 0));
                            broke = true;
                        }
                    }
                }
            }
        }
        self.in_wall = in_wall;
        if broke {
            events.particles.push((
                crate::domain::combat::packets::PARTICLE_EXPLOSION,
                (dragon.x + sin * 6.5, dragon.y + 1.0, dragon.z - cos * 6.5),
                (0.0, 0.0, 0.0),
                0.0,
                1,
            ));
        }
    }

    fn touch(&mut self, players: &[EndPlayer], events: &mut EndEvents) {
        if self.clock % 10 != 0 {
            return;
        }
        let Some(dragon) = self.dragon else {
            return;
        };
        let sitting = matches!(self.phase, PHASE_SCANNING | PHASE_ROAR | PHASE_FLAMING);
        for player in players {
            let gap = distance(player.x, player.y, player.z, dragon.x, dragon.y + 3.0, dragon.z);
            let (amount, close) = if self.phase == PHASE_CHARGE && gap < 6.0 {
                (10.0, true)
            } else if !sitting && gap < 8.0 {
                (5.0, true)
            } else {
                (0.0, false)
            };
            if close {
                events.damage.push(EndHit {
                    player_id: player.id,
                    amount,
                    kind: DamageKind::MobAttack,
                    at: (dragon.x, dragon.y, dragon.z),
                    message: "fue embestido por el dragón",
                });
            }
        }
    }

    /// Nodos de `EnderDragon.findClosestNode`: 12 a radio 60 y 12 más adentro.
    fn node_at(&self, index: i32, get: &impl Fn(BlockCoord) -> i32) -> (f64, f64, f64) {
        let index = index.rem_euclid(24);
        let (x, z, lift) = if index < 12 {
            let angle = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 12.0 * f64::from(index));
            ((60.0 * angle.cos()).floor(), (60.0 * angle.sin()).floor(), 5.0)
        } else if index < 20 {
            let step = index - 12;
            let angle = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 8.0 * f64::from(step));
            ((40.0 * angle.cos()).floor(), (40.0 * angle.sin()).floor(), 15.0)
        } else {
            let step = index - 20;
            let angle = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 4.0 * f64::from(step));
            ((20.0 * angle.cos()).floor(), (20.0 * angle.sin()).floor(), 5.0)
        };
        let mut ground = 60.0;
        for y in (40..160).rev() {
            if heightmap::is_motion_blocking(get(BlockCoord::new(x as i32, y, z as i32))) {
                ground = f64::from(y);
                break;
            }
        }
        (x + 0.5, (ground + lift).max(70.0), z + 0.5)
    }

    fn nearest_player(&self, players: &[EndPlayer]) -> Option<EndPlayer> {
        let Some(dragon) = self.dragon else {
            return None;
        };
        nearest(players, dragon.x, dragon.y, dragon.z)
    }

    fn distance_to(&self, aim: (f64, f64, f64)) -> f64 {
        let Some(dragon) = self.dragon else {
            return 0.0;
        };
        distance(dragon.x, dragon.y, dragon.z, aim.0, aim.1, aim.2)
    }

    fn facing(&self, dx: f64, dz: f64) -> bool {
        let Some(dragon) = self.dragon else {
            return false;
        };
        wrap_degrees(dragon_yaw(dx, dz) - dragon.yaw).abs() < 10.0
    }

    fn roll(&self, bound: i32) -> i32 {
        if bound <= 1 {
            return 0;
        }
        let mixed = self
            .seed
            .wrapping_mul(0x9E37_79B9_7F4A_7C15u64 as i64)
            .wrapping_add(i64::from(self.clock))
            .wrapping_mul(i64::from(self.phase_time) + 1);
        (mixed.unsigned_abs() % u64::from(bound as u32)) as i32
    }
}

/// Yaw cuyo avance `(sin yaw, -cos yaw)` apunta a `(dx, dz)`. No es el de un mob.
fn dragon_yaw(dx: f64, dz: f64) -> f32 {
    dx.atan2(-dz).to_degrees() as f32
}

fn wrap_degrees(mut yaw: f32) -> f32 {
    while yaw <= -180.0 {
        yaw += 360.0;
    }
    while yaw > 180.0 {
        yaw -= 360.0;
    }
    yaw
}
