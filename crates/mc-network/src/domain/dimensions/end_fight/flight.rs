// Vuelo del dragón como `EnderDragon`, grafo A* de 24 nodos, hitbox en 8 partes y sus fases.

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
const PHASE_HOVER: u8 = 10;

/// Grafo de adyacencia exacto de `EnderDragon` entre los 24 nodos del anillo.
const ADJACENCY: [u32; 24] = [
    6146, 8197, 8202, 16404, 32808, 32848, 65696, 131392, 131712, 263424, 526848, 525313, 1581057,
    3166214, 2138120, 6373424, 4358208, 12910976, 9044480, 9706496, 15216640, 13688832, 11763712,
    8257536,
];

impl EndFight {
    fn tick_dragon_timers(&mut self) {
        if let Some(dragon) = self.dragon.as_mut() {
            dragon.hurt_time = dragon.hurt_time.saturating_sub(1);
            dragon.invulnerable = dragon.invulnerable.saturating_sub(1);
            if dragon.invulnerable == 0 {
                dragon.last_hurt = 0.0;
            }
        }
        self.touch_cooldowns.retain(|_, ticks| {
            *ticks = ticks.saturating_sub(1);
            *ticks > 0
        });
    }

    fn record_history(dragon: &mut Dragon) {
        dragon.history_head = (dragon.history_head + 1) & 63;
        dragon.history[dragon.history_head] = (dragon.y, dragon.yaw);
    }

    fn latency_pos(dragon: &Dragon, ticks_ago: usize) -> (f64, f32) {
        let idx = (dragon.history_head + 64 - (ticks_ago & 63)) & 63;
        dragon.history[idx]
    }

    fn is_sitting_phase(phase: u8) -> bool {
        matches!(phase, PHASE_SCANNING | PHASE_ROAR | PHASE_FLAMING | PHASE_HOVER)
    }

    fn update_dragon_parts(&mut self) {
        let sitting = Self::is_sitting_phase(self.phase);
        let Some(mut dragon) = self.dragon else {
            return;
        };
        let (y5, _) = Self::latency_pos(&dragon, 5);
        let (y10, _) = Self::latency_pos(&dragon, 10);
        let (y0, _) = Self::latency_pos(&dragon, 0);
        let pitch_rad = ((y5 - y10) * 10.0).to_radians();
        let cos_p = pitch_rad.cos();
        let sin_p = pitch_rad.sin();
        let yaw_rad = f64::from(dragon.yaw).to_radians();
        let sin_y = yaw_rad.sin();
        let cos_y = yaw_rad.cos();
        let head_y_off = if sitting { -1.0 } else { y5 - y0 };

        dragon.parts[0] = DragonPart {
            x: dragon.x + sin_y * 6.5 * cos_p,
            y: dragon.y + head_y_off + sin_p * 6.5,
            z: dragon.z - cos_y * 6.5 * cos_p,
            width: 1.0,
            height: 1.0,
        };
        dragon.parts[1] = DragonPart {
            x: dragon.x + sin_y * 5.5 * cos_p,
            y: dragon.y + head_y_off + sin_p * 5.5,
            z: dragon.z - cos_y * 5.5 * cos_p,
            width: 3.0,
            height: 3.0,
        };
        dragon.parts[2] = DragonPart {
            x: dragon.x + sin_y * 0.5,
            y: dragon.y,
            z: dragon.z - cos_y * 0.5,
            width: 5.0,
            height: 3.0,
        };
        for k in 0..3 {
            let (ty, tyaw) = Self::latency_pos(&dragon, 12 + k * 2);
            let rot = f64::from(wrap_degrees(dragon.yaw + wrap_degrees(tyaw - dragon.yaw))).to_radians();
            let tail_sin = rot.sin();
            let tail_cos = rot.cos();
            let extend = f64::from((k as u8 + 1) * 2);
            dragon.parts[3 + k] = DragonPart {
                x: dragon.x - (sin_y * 1.5 + tail_sin * extend) * cos_p,
                y: dragon.y + (ty - y0) - (extend + 1.5) * sin_p + 1.5,
                z: dragon.z + (cos_y * 1.5 + tail_cos * extend) * cos_p,
                width: 2.0,
                height: 2.0,
            };
        }
        dragon.parts[6] = DragonPart {
            x: dragon.x + cos_y * 4.5,
            y: dragon.y + 2.0,
            z: dragon.z + sin_y * 4.5,
            width: 4.0,
            height: 2.0,
        };
        dragon.parts[7] = DragonPart {
            x: dragon.x - cos_y * 4.5,
            y: dragon.y + 2.0,
            z: dragon.z - sin_y * 4.5,
            width: 4.0,
            height: 2.0,
        };
        self.dragon = Some(dragon);
    }

    fn dragon_head_look(dragon: &Dragon, phase: u8) -> (f64, f64, f64) {
        let yaw_rad = f64::from(dragon.yaw).to_radians();
        let pitch_deg = if Self::is_sitting_phase(phase) {
            -45.0_f64
        } else {
            let (y5, _) = Self::latency_pos(dragon, 5);
            let (y0, _) = Self::latency_pos(dragon, 0);
            ((y5 - y0) * 6.0).clamp(-45.0, 45.0)
        };
        let pitch_rad = pitch_deg.to_radians();
        let cos_p = pitch_rad.cos();
        (
            yaw_rad.sin() * cos_p,
            -pitch_rad.sin(),
            -yaw_rad.cos() * cos_p,
        )
    }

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
        if let Some(dragon) = self.dragon.as_mut() {
            Self::record_history(dragon);
        }
        self.phase_time = self.phase_time.saturating_add(1);
        match self.phase {
            PHASE_STRAFE => self.tick_strafe(players, get, allocate, events),
            PHASE_APPROACH => self.tick_approach(players, get),
            PHASE_LANDING => self.tick_landing(get),
            PHASE_TAKEOFF => self.tick_takeoff(get),
            PHASE_ROAR => self.tick_roar(),
            PHASE_FLAMING => self.tick_flaming(get, allocate, events),
            PHASE_SCANNING => self.tick_scanning(players),
            PHASE_CHARGE => self.tick_charge(),
            PHASE_HOVER => self.tick_hover(),
            _ => self.tick_holding(players, get),
        }
        let sitting = matches!(self.phase, PHASE_SCANNING | PHASE_ROAR | PHASE_FLAMING);
        if sitting {
            self.sit(get);
        } else {
            let fly_speed = match self.phase {
                PHASE_CHARGE | PHASE_DYING => 3.0,
                PHASE_LANDING => 1.5,
                PHASE_HOVER => 1.0,
                _ => 0.6,
            };
            self.glide(fly_speed);
        }
        self.update_dragon_parts();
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

    fn set_phase(&mut self, phase: u8, events: Option<&mut EndEvents>) {
        if self.phase == phase {
            return;
        }
        if self.phase == PHASE_FLAMING {
            if let Some(cloud_id) = self.flame_cloud_id.take() {
                self.clouds.retain(|c| c.id != cloud_id);
                if let Some(ev) = events {
                    ev.remove.push(cloud_id);
                } else {
                    self.pending.remove.push(cloud_id);
                }
            }
        }
        self.phase = phase;
        self.phase_time = 0;
        self.phase_changed = true;
        self.path.clear();
        self.path_idx = 0;
        if phase == PHASE_STRAFE {
            self.charge = 0;
        }
        if phase == PHASE_FLAMING {
            self.flame_count += 1;
        }
        if matches!(phase, PHASE_TAKEOFF | PHASE_HOLDING | PHASE_HOVER) {
            if phase == PHASE_TAKEOFF {
                self.flame_count = 0;
            }
            self.aim = None;
        }
        if phase != PHASE_STRAFE {
            self.strafe_target = None;
        }
        if matches!(phase, PHASE_SCANNING | PHASE_ROAR | PHASE_FLAMING) {
            self.sitting_damage = 0.0;
        }
    }

    fn ensure_nodes(&mut self, get: &impl Fn(BlockCoord) -> i32) -> [(i32, i32, i32); 24] {
        if let Some(nodes) = self.nodes {
            return nodes;
        }
        let mut nodes = [(0, 73, 0); 24];
        for (index, slot) in nodes.iter_mut().enumerate() {
            let (x, z, lift) = if index < 12 {
                let angle = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 12.0 * (index as f64));
                ((60.0 * angle.cos()).floor() as i32, (60.0 * angle.sin()).floor() as i32, 5)
            } else if index < 20 {
                let step = (index - 12) as f64;
                let angle = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 8.0 * step);
                ((40.0 * angle.cos()).floor() as i32, (40.0 * angle.sin()).floor() as i32, 15)
            } else {
                let step = (index - 20) as f64;
                let angle = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 4.0 * step);
                ((20.0 * angle.cos()).floor() as i32, (20.0 * angle.sin()).floor() as i32, 5)
            };
            let mut ground = 60;
            for y in (40..160).rev() {
                if heightmap::is_motion_blocking(get(BlockCoord::new(x, y, z))) {
                    ground = y + 1;
                    break;
                }
            }
            *slot = (x, (ground + lift).max(73), z);
        }
        self.nodes = Some(nodes);
        nodes
    }

    fn closest_node(&mut self, x: f64, y: f64, z: f64, get: &impl Fn(BlockCoord) -> i32) -> usize {
        let nodes = self.ensure_nodes(get);
        let start = if self.mask == 0 { 12 } else { 0 };
        let mut best = start;
        let mut best_d2 = f64::INFINITY;
        for (i, &(nx, ny, nz)) in nodes.iter().enumerate().skip(start) {
            let dx = f64::from(nx) - x;
            let dy = f64::from(ny) - y;
            let dz = f64::from(nz) - z;
            let d2 = dx * dx + dy * dy + dz * dz;
            if d2 < best_d2 {
                best_d2 = d2;
                best = i;
            }
        }
        best
    }

    fn find_path(
        &mut self,
        from: usize,
        to: usize,
        final_node: Option<(f64, f64, f64)>,
        get: &impl Fn(BlockCoord) -> i32,
    ) -> Vec<(f64, f64, f64)> {
        let nodes = self.ensure_nodes(get);
        let dist = |a: usize, b: usize| -> f64 {
            let dx = f64::from(nodes[a].0 - nodes[b].0);
            let dy = f64::from(nodes[a].1 - nodes[b].1);
            let dz = f64::from(nodes[a].2 - nodes[b].2);
            (dx * dx + dy * dy + dz * dz).sqrt()
        };
        let mut open = vec![from];
        let mut in_open = [false; 24];
        in_open[from] = true;
        let mut closed = [false; 24];
        let mut g = [f64::INFINITY; 24];
        let mut f = [f64::INFINITY; 24];
        let mut came_from = [None; 24];
        g[from] = 0.0;
        f[from] = dist(from, to);

        while !open.is_empty() {
            let mut best_pos = 0;
            for i in 1..open.len() {
                if f[open[i]] < f[open[best_pos]] {
                    best_pos = i;
                }
            }
            let cur = open.swap_remove(best_pos);
            in_open[cur] = false;
            if cur == to {
                let mut indices = vec![cur];
                let mut walk = cur;
                while let Some(prev) = came_from[walk] {
                    indices.push(prev);
                    walk = prev;
                }
                indices.reverse();
                let mut path: Vec<(f64, f64, f64)> = indices
                    .into_iter()
                    .map(|idx| {
                        let (nx, ny, nz) = nodes[idx];
                        (f64::from(nx), f64::from(ny), f64::from(nz))
                    })
                    .collect();
                if let Some(extra) = final_node {
                    path.push(extra);
                }
                return path;
            }
            closed[cur] = true;
            for next in 0..24 {
                if ADJACENCY[cur] & (1 << next) == 0 || closed[next] {
                    continue;
                }
                let tentative = g[cur] + dist(cur, next);
                if tentative < g[next] {
                    came_from[next] = Some(cur);
                    g[next] = tentative;
                    f[next] = tentative + dist(next, to);
                    if !in_open[next] {
                        in_open[next] = true;
                        open.push(next);
                    }
                }
            }
        }
        let (nx, ny, nz) = nodes[to];
        let mut out = vec![(f64::from(nx), f64::from(ny), f64::from(nz))];
        if let Some(extra) = final_node {
            out.push(extra);
        }
        out
    }

    fn ring_step_index(&mut self, current: usize) -> usize {
        if self.roll(8) == 0 {
            self.clockwise = !self.clockwise;
            return (current + 6) % 12;
        }
        if self.clockwise {
            (current + 1) % 12
        } else {
            (current + 11) % 12
        }
    }

    fn start_ring_path(&mut self, final_node: Option<(f64, f64, f64)>, get: &impl Fn(BlockCoord) -> i32) {
        let Some(dragon) = self.dragon else {
            return;
        };
        let from = self.closest_node(dragon.x, dragon.y, dragon.z, get);
        let mut next = self.ring_step_index(from);
        if self.mask == 0 {
            next = (next % 12) + 12;
            if next >= 20 {
                next = 12 + (next % 8);
            }
        }
        self.node = next as i32;
        let path = self.find_path(from, next, final_node, get);
        self.path = path;
        self.path_idx = usize::from(self.path.len() > 1);
        self.pick_path_target(false);
    }

    fn advance_path_if_ready(&mut self, final_only_flat_y: bool) -> bool {
        let arrived = self.aim.is_none_or(|aim| self.distance_to(aim) < 10.0);
        if !arrived {
            return false;
        }
        if self.path_idx + 1 < self.path.len() {
            self.path_idx += 1;
            self.pick_path_target(final_only_flat_y);
            false
        } else {
            true
        }
    }

    fn pick_path_target(&mut self, flat_y: bool) {
        let Some(&node) = self.path.get(self.path_idx) else {
            self.aim = None;
            return;
        };
        let lift = if flat_y {
            0.0
        } else {
            let Some(dragon) = self.dragon else {
                self.aim = Some(node);
                return;
            };
            let mut y = node.1;
            while y < node.1 + 10.0 {
                let extra = f64::from(self.roll(20));
                if y + extra >= node.1 {
                    y = node.1 + extra;
                    break;
                }
                let _ = dragon.id;
            }
            y - node.1
        };
        self.aim = Some((node.0, node.1 + lift, node.2));
    }

    fn tick_holding(&mut self, players: &[EndPlayer], get: &impl Fn(BlockCoord) -> i32) {
        if self.path.is_empty() {
            self.start_ring_path(None, get);
        }
        if !self.advance_path_if_ready(false) {
            return;
        }
        let crystals = self.crystals_alive() as i32;
        if self.roll(crystals + 3) == 0 {
            self.set_phase(PHASE_APPROACH, None);
            return;
        }
        let perch = perch_at(get);
        if let Some(player) = nearest(players, perch.0, perch.1, perch.2) {
            let dist = distance(player.x, player.y, player.z, perch.0, perch.1, perch.2);
            if self.roll((dist / 512.0) as i32 + 2) == 0 || self.roll(crystals + 2) == 0 {
                self.strafe_begin(player, get);
                return;
            }
        }
        self.start_ring_path(None, get);
    }

    fn strafe_begin(&mut self, player: EndPlayer, get: &impl Fn(BlockCoord) -> i32) {
        self.set_phase(PHASE_STRAFE, None);
        self.strafe_target = Some(player.id);
        let Some(dragon) = self.dragon else {
            return;
        };
        let from = self.closest_node(dragon.x, dragon.y, dragon.z, get);
        let p_node = self.closest_node(player.x, player.y, player.z, get);
        let target_idx = if from == p_node {
            (from + 1) % 24
        } else {
            p_node
        };
        let path = self.find_path(from, target_idx, None, get);
        self.path = path;
        self.path_idx = usize::from(self.path.len() > 1);
        self.pick_path_target(false);
    }

    fn tick_strafe(
        &mut self,
        players: &[EndPlayer],
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        let target = self
            .strafe_target
            .and_then(|id| players.iter().copied().find(|p| p.id == id))
            .or_else(|| self.nearest_player(players));
        let Some(player) = target else {
            self.set_phase(PHASE_HOLDING, Some(events));
            return;
        };
        if self.advance_path_if_ready(false) {
            self.start_ring_path(None, get);
        }
        let Some(dragon) = self.dragon else {
            return;
        };
        let mut target_y = player.y + 0.5;
        let dx = player.x - dragon.x;
        let dz = player.z - dragon.z;
        let flat = dx.hypot(dz);
        target_y += (0.4 + flat / 80.0 - 1.0).min(10.0);
        if self.path_idx + 1 >= self.path.len() {
            self.aim = Some((player.x, target_y, player.z));
        }

        let d2 = (player.x - dragon.x).powi(2)
            + (player.y - dragon.y).powi(2)
            + (player.z - dragon.z).powi(2);
        let eye_y = dragon.y + 6.8;
        let has_los = has_line_of_sight((dragon.x, eye_y, dragon.z), (player.x, player.y + 1.62, player.z), get);
        if d2 < 4096.0 && has_los {
            self.charge += 1;
            if self.charge >= 5 && self.facing(player.x - dragon.x, player.z - dragon.z) {
                self.shoot(player, allocate, events);
                self.charge = 0;
                self.set_phase(PHASE_HOLDING, Some(events));
            }
        } else if self.charge > 0 {
            self.charge -= 1;
        }
    }

    fn tick_approach(&mut self, players: &[EndPlayer], get: &impl Fn(BlockCoord) -> i32) {
        let perch = perch_at(get);
        if self.path.is_empty() {
            let Some(dragon) = self.dragon else {
                return;
            };
            let from = self.closest_node(dragon.x, dragon.y, dragon.z, get);
            let final_node = nearest(players, perch.0, perch.1, perch.2).map(|player| {
                let dx = player.x - perch.0;
                let dz = player.z - perch.2;
                let len = dx.hypot(dz).max(0.001);
                (-dx / len * 40.0, 105.0, -dz / len * 40.0)
            });
            let to = self.closest_node(perch.0, perch.1, perch.2, get);
            self.path = self.find_path(from, to, final_node, get);
            self.path_idx = usize::from(self.path.len() > 1);
            self.pick_path_target(true);
        }
        if self.advance_path_if_ready(true) {
            self.set_phase(PHASE_LANDING, None);
            self.aim = Some(perch);
        }
    }

    fn tick_landing(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        let perch = perch_at(get);
        self.aim = Some(perch);
        let Some(dragon) = self.dragon else {
            return;
        };
        let d2 = (perch.0 - dragon.x).powi(2)
            + (perch.1 - dragon.y).powi(2)
            + (perch.2 - dragon.z).powi(2);
        if d2 < 1.0 {
            self.set_phase(PHASE_SCANNING, None);
        }
    }

    fn tick_takeoff(&mut self, get: &impl Fn(BlockCoord) -> i32) {
        if self.phase_time == 1 || self.path.is_empty() {
            if let Some(dragon) = self.dragon {
                let look = Self::dragon_head_look(&dragon, PHASE_TAKEOFF);
                let target = (-look.0 * 40.0, 105.0, -look.2 * 40.0);
                let from = self.closest_node(dragon.x, dragon.y, dragon.z, get);
                let to = self.closest_node(target.0, target.1, target.2, get);
                self.path = self.find_path(from, to, None, get);
                self.path_idx = usize::from(self.path.len() > 1);
                self.pick_path_target(false);
            }
        }
        let _ = self.advance_path_if_ready(false);
        let perch = perch_at(get);
        if self.phase_time > 20 && self.distance_to(perch) > 12.0 {
            self.set_phase(PHASE_HOLDING, None);
        }
    }

    fn tick_roar(&mut self) {
        if self.phase_time >= 40 {
            self.set_phase(PHASE_FLAMING, None);
        }
    }

    fn tick_flaming(
        &mut self,
        get: &impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
        events: &mut EndEvents,
    ) {
        if self.phase_time == 10 {
            let Some(dragon) = self.dragon else {
                return;
            };
            let look = Self::dragon_head_look(&dragon, PHASE_FLAMING);
            let head = dragon.parts[0];
            let cx = head.x + look.0 * 2.5;
            let cz = head.z + look.2 * 2.5;
            let mut cy = dragon.y.round() as i32;
            while cy > 0 && heightmap::is_motion_blocking(get(BlockCoord::new(cx.floor() as i32, cy - 1, cz.floor() as i32))) == false {
                if (dragon.y as i32 - cy) > 16 {
                    cy = perch_at(get).1 as i32;
                    break;
                }
                cy -= 1;
            }
            let cloud_y = f64::from(cy).max(perch_at(get).1);
            let id = self.spawn_cloud(
                cx,
                cloud_y,
                cz,
                5.0,
                0.0,
                0,
                200,
                3.0,
                allocate,
                events,
            );
            self.flame_cloud_id = Some(id);
        }
        if self.phase_time >= 200 {
            if self.flame_count >= 4 {
                self.set_phase(PHASE_TAKEOFF, Some(events));
            } else {
                self.set_phase(PHASE_SCANNING, Some(events));
            }
        }
    }

    fn tick_scanning(&mut self, players: &[EndPlayer]) {
        let Some(mut dragon) = self.dragon else {
            return;
        };
        let near_20 = players.iter().copied().find(|player| {
            (player.y - dragon.y).abs() <= 10.0
                && distance(player.x, 0.0, player.z, dragon.x, 0.0, dragon.z) <= 20.0
        });
        if let Some(player) = near_20 {
            let look = Self::dragon_head_look(&dragon, PHASE_SCANNING);
            let dx = player.x - dragon.x;
            let dz = player.z - dragon.z;
            let len = dx.hypot(dz).max(0.001);
            let l_len = look.0.hypot(look.2).max(0.001);
            let dot = (look.0 / l_len) * (dx / len) + (look.2 / l_len) * (dz / len);
            let angle = dot.clamp(-1.0, 1.0).acos().to_degrees();
            if angle < 0.0 || angle > 10.0 {
                let desired = dragon_yaw(dx, dz);
                let delta = wrap_degrees(desired - dragon.yaw).clamp(-50.0, 50.0);
                dragon.yaw_rate = dragon.yaw_rate * 0.8 + delta * 0.7;
                dragon.yaw = wrap_degrees(dragon.yaw + dragon.yaw_rate * 0.1);
                self.dragon = Some(dragon);
            }
            if self.phase_time > 25 && angle.abs() <= 10.0 {
                self.set_phase(PHASE_ROAR, None);
            }
            return;
        }
        if self.phase_time >= 100 {
            if let Some(player) = players.iter().find(|player| {
                distance(player.x, player.y, player.z, dragon.x, dragon.y, dragon.z) <= 150.0
            }) {
                self.aim = Some((player.x, player.y, player.z));
                self.set_phase(PHASE_CHARGE, None);
            } else {
                self.set_phase(PHASE_TAKEOFF, None);
            }
        }
    }

    fn tick_charge(&mut self) {
        let done = self.aim.is_none_or(|aim| self.distance_to(aim) < 10.0)
            || (self.phase_time >= 10 && self.in_wall)
            || self.phase_time > 80;
        if done {
            self.set_phase(PHASE_HOLDING, None);
        }
    }

    fn tick_hover(&mut self) {
        if let Some(dragon) = self.dragon {
            self.aim.get_or_insert((dragon.x, dragon.y, dragon.z));
        }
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
        dragon.vx *= 0.5;
        dragon.vy *= 0.8;
        dragon.vz *= 0.5;
        let (dx, dy, dz) = (perch.0 - dragon.x, perch.1 - dragon.y, perch.2 - dragon.z);
        let gap = (dx * dx + dy * dy + dz * dz).sqrt();
        if gap > 0.05 {
            let step = gap.min(0.25) / gap;
            dragon.x += dx * step;
            dragon.y += dy * step;
            dragon.z += dz * step;
        }
    }

    /// `EnderDragon.aiStep`: giro + empuje 3D en dirección `(sin yaw, vy, -cos yaw)`.
    fn glide(&mut self, fly_speed: f64) {
        let Some(aim) = self.aim else {
            if let Some(dragon) = self.dragon.as_mut() {
                dragon.vx *= 0.91;
                dragon.vy *= 0.9100000262260437;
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
        dragon.yaw = wrap_degrees(dragon.yaw);
        let (dx, dy, dz) = (aim.0 - dragon.x, aim.1 - dragon.y, aim.2 - dragon.z);
        let dist2 = dx * dx + dy * dy + dz * dz;
        let horizontal = dx.hypot(dz);
        let yd = if horizontal > 0.0 {
            (dy / horizontal).clamp(-fly_speed, fly_speed)
        } else {
            0.0
        };
        dragon.vy += yd * 0.01;

        let desired = wrap_degrees(180.0 - (dx.atan2(dz).to_degrees() as f32));
        let turn = wrap_degrees(desired - dragon.yaw).clamp(-50.0, 50.0);
        let rot = (dragon.vx.hypot(dragon.vz) + 1.0) as f32;
        let turn_speed = if self.phase == PHASE_LANDING {
            rot.min(40.0) / rot
        } else {
            0.7 / rot.min(40.0) / rot
        };
        dragon.yaw_rate = dragon.yaw_rate * 0.8 + turn * turn_speed;
        dragon.yaw = wrap_degrees(dragon.yaw + dragon.yaw_rate * 0.1);

        let yaw_rad = f64::from(dragon.yaw).to_radians();
        let (dir_x, dir_y, dir_z) = (yaw_rad.sin(), dragon.vy, -yaw_rad.cos());
        let dir_len = (dir_x * dir_x + dir_y * dir_y + dir_z * dir_z).sqrt().max(1e-6);
        let aim_len = dist2.sqrt().max(1e-6);
        let dot_3d = (dir_x / dir_len) * (dx / aim_len)
            + (dir_y / dir_len) * (dy / aim_len)
            + (dir_z / dir_len) * (dz / aim_len);
        let factor = ((dot_3d + 0.5) / 1.5).max(0.0);
        let span = 2.0 / (dist2 + 1.0);
        let accel = 0.06 * (factor * span + (1.0 - span));
        dragon.vx += yaw_rad.sin() * accel;
        dragon.vz += -yaw_rad.cos() * accel;

        let vel_len = (dragon.vx * dragon.vx + dragon.vy * dragon.vy + dragon.vz * dragon.vz).sqrt();
        let along = if vel_len > 1e-6 {
            (dragon.vx / vel_len) * (dir_x / dir_len)
                + (dragon.vy / vel_len) * (dir_y / dir_len)
                + (dragon.vz / vel_len) * (dir_z / dir_len)
        } else {
            0.0
        };
        let slide = 0.8 + 0.15 * (along + 1.0) / 2.0;
        let step = if self.in_wall { 0.8 } else { 1.0 };
        dragon.vx *= slide;
        dragon.vy *= 0.9100000262260437;
        dragon.vz *= slide;
        dragon.x += dragon.vx * step;
        dragon.y += dragon.vy * step;
        dragon.z += dragon.vz * step;
    }

    fn check_walls(&mut self, get: &impl Fn(BlockCoord) -> i32, events: &mut EndEvents) {
        let Some(dragon) = self.dragon else {
            return;
        };
        let mut in_wall = false;
        let mut broke = false;
        for part in [dragon.parts[0], dragon.parts[1], dragon.parts[2]] {
            let half = part.width * 0.5;
            let min_x = (part.x - half).floor() as i32;
            let max_x = (part.x + half).floor() as i32;
            let min_y = part.y.floor() as i32;
            let max_y = (part.y + part.height).floor() as i32;
            let min_z = (part.z - half).floor() as i32;
            let max_z = (part.z + half).floor() as i32;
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
            let head = dragon.parts[0];
            events.particles.push((
                crate::domain::combat::packets::PARTICLE_EXPLOSION,
                (head.x, head.y + 0.5, head.z),
                (0.0, 0.0, 0.0),
                0.0,
                1,
            ));
        }
    }

    /// `EnderDragon.knockBack` (alas) y `hurt` (cabeza/cuello) con las 8 partes reales.
    fn touch(&mut self, players: &[EndPlayer], events: &mut EndEvents) {
        let Some(dragon) = self.dragon else {
            return;
        };
        if dragon.hurt_time > 0 || dragon.health <= 0.0 {
            return;
        }
        let sitting = Self::is_sitting_phase(self.phase);
        let body = dragon.parts[2];
        let wings = [dragon.parts[6], dragon.parts[7]];
        let heads = [dragon.parts[0], dragon.parts[1]];
        for player in players {
            if self.touch_cooldowns.contains_key(&player.id) {
                continue;
            }
            let hit_wing = wings
                .iter()
                .any(|w| intersects_player(*w, 4.0, 2.0, -2.0, *player));
            if hit_wing {
                let dx = player.x - body.x;
                let dz = player.z - body.z;
                let len = dx.hypot(dz).max(0.001);
                events.push.push(EndPush {
                    player_id: player.id,
                    vx: dx / len * 4.0,
                    vy: 0.2,
                    vz: dz / len * 4.0,
                });
                if !sitting {
                    events.damage.push(EndHit {
                        player_id: player.id,
                        amount: 5.0,
                        kind: DamageKind::MobAttack,
                        at: (dragon.x, dragon.y, dragon.z),
                        message: "fue golpeado por un ala del dragón",
                    });
                }
                self.touch_cooldowns.insert(player.id, 6);
                continue;
            }
            let hit_head = heads
                .iter()
                .any(|h| intersects_player(*h, 1.0, 1.0, 0.0, *player));
            if hit_head {
                events.damage.push(EndHit {
                    player_id: player.id,
                    amount: 10.0,
                    kind: DamageKind::MobAttack,
                    at: (dragon.x, dragon.y, dragon.z),
                    message: "fue embestido por el dragón",
                });
                self.touch_cooldowns.insert(player.id, 6);
            }
        }
    }

    fn nearest_player(&self, players: &[EndPlayer]) -> Option<EndPlayer> {
        let dragon = self.dragon?;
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

fn has_line_of_sight(from: (f64, f64, f64), to: (f64, f64, f64), get: &impl Fn(BlockCoord) -> i32) -> bool {
    let steps = (distance(from.0, from.1, from.2, to.0, to.1, to.2) * 2.0)
        .ceil()
        .clamp(1.0, 128.0) as usize;
    for i in 1..steps {
        let t = (i as f64) / (steps as f64);
        let x = from.0 + (to.0 - from.0) * t;
        let y = from.1 + (to.1 - from.1) * t;
        let z = from.2 + (to.2 - from.2) * t;
        let state = get(BlockCoord::new(x.floor() as i32, y.floor() as i32, z.floor() as i32));
        if state != 0 && heightmap::is_motion_blocking(state) {
            return false;
        }
    }
    true
}

fn intersects_player(part: DragonPart, inflate_xz: f64, inflate_y: f64, y_shift: f64, player: EndPlayer) -> bool {
    let half_xz = part.width * 0.5 + inflate_xz;
    let p_min_x = player.x - 0.3;
    let p_max_x = player.x + 0.3;
    let p_min_y = player.y;
    let p_max_y = player.y + 1.8;
    let p_min_z = player.z - 0.3;
    let p_max_z = player.z + 0.3;

    let min_x = part.x - half_xz;
    let max_x = part.x + half_xz;
    let min_y = part.y + y_shift - inflate_y;
    let max_y = part.y + part.height + y_shift + inflate_y;
    let min_z = part.z - half_xz;
    let max_z = part.z + half_xz;

    p_max_x >= min_x
        && p_min_x <= max_x
        && p_max_y >= min_y
        && p_min_y <= max_y
        && p_max_z >= min_z
        && p_min_z <= max_z
}

/// Yaw cuyo avance `(sin yaw, -cos yaw)` apunta a `(dx, dz)`. No es el de un mob.
fn dragon_yaw(dx: f64, dz: f64) -> f32 {
    180.0 - (dx.atan2(dz).to_degrees() as f32)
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
