// El End dentro del mundo: semilla de los pilares, la pelea, los endermen y el
// texto con el que se recuerda si el dragón ya murió.

use super::dimensions::end_fight::{
    self, EndBody, EndEvents, EndPlayer, GatewayConfig, GatewayTrip,
};
use super::dimensions::Dimension;

impl WorldState {
    /// Semilla del nivel. Los cristales se sientan en los pilares de esa semilla.
    pub fn set_world_seed(&mut self, seed: i64) {
        self.end.set_seed(seed);
    }

    pub fn dragon_defeated(&self) -> bool {
        self.end.dragon_dead()
    }

    pub fn end_contains(&self, entity_id: i32) -> bool {
        self.end.contains(entity_id)
    }

    pub fn end_bodies(&self) -> Vec<EndBody> {
        self.end.bodies()
    }

    pub fn end_boss_bar(&self) -> Option<(i32, f32)> {
        self.end.boss_bar()
    }

    pub fn end_living_data(&self) -> Vec<super::dimensions::end_fight::EndData> {
        self.end.living_data()
    }

    /// Líneas `@` de la pelea. Vacío fuera del End, para no tocar los otros archivos.
    pub fn end_settings_text(&self) -> String {
        if self.dimension != Dimension::End {
            return String::new();
        }
        use std::fmt::Write as _;
        let mut text = format!(
            "@dragon_dead {}\n@previously_killed {}\n@crystals {}\n@gateways {}\n@exit {}\n",
            u8::from(self.end.dragon_dead()),
            u8::from(self.end.previously_killed()),
            self.end.crystal_mask(),
            self.end.gateway_count(),
            u8::from(self.end.exit_built()),
        );
        let mut entries: Vec<_> = self.end.gateway_configs().collect();
        entries.sort_by_key(|(pos, _)| (pos.x, pos.y, pos.z));
        for (pos, cfg) in entries {
            let _ = writeln!(
                text,
                "@gateway {} {} {} {} {} {} {}",
                pos.x,
                pos.y,
                pos.z,
                cfg.exit.x,
                cfg.exit.y,
                cfg.exit.z,
                u8::from(cfg.exact)
            );
        }
        text
    }

    /// Una línea `@clave valor` de la pelea. `false` si la clave no es suya.
    pub fn apply_end_line(&mut self, rest: &str) -> bool {
        let mut parts = rest.split_whitespace();
        let Some(key) = parts.next() else {
            return false;
        };
        if !matches!(
            key,
            "dragon_dead" | "previously_killed" | "crystals" | "gateways" | "exit" | "gateway"
        ) {
            return false;
        }
        if key == "gateway" {
            let nums: Vec<i32> = parts.filter_map(|p| p.parse().ok()).collect();
            if let [gx, gy, gz, ex, ey, ez, exact] = nums[..] {
                self.end.restore_gateway_config(
                    BlockCoord::new(gx, gy, gz),
                    BlockCoord::new(ex, ey, ez),
                    exact != 0,
                );
            }
            return true;
        }
        let Some(value) = parts.next() else {
            return false;
        };
        match key {
            "dragon_dead" => {
                if let Ok(flag) = value.parse::<u8>() {
                    self.end.restore_dead(flag != 0);
                }
            }
            "previously_killed" => {
                if let Ok(flag) = value.parse::<u8>() {
                    self.end.restore_previously_killed(flag != 0);
                }
            }
            "crystals" => {
                if let Ok(mask) = value.parse::<u32>() {
                    self.end.restore_crystals(mask);
                }
            }
            "gateways" => {
                if let Ok(count) = value.parse::<u8>() {
                    self.end.restore_gateways(count);
                }
            }
            "exit" => {
                if let Ok(flag) = value.parse::<u8>() {
                    self.end.restore_exit(flag != 0);
                }
            }
            _ => {}
        }
        true
    }

    /// Avanza la pelea. Los bloques que cambia ya quedan puestos en el mundo.
    pub fn step_end(&mut self, players: &[MobTarget], mut allocate: impl FnMut() -> i32) -> EndEvents {
        if self.dimension != Dimension::End {
            return EndEvents::default();
        }
        let here: Vec<EndPlayer> = players
            .iter()
            .filter(|player| !player.y.is_nan())
            .map(|player| EndPlayer {
                id: player.entity_id,
                x: player.x,
                y: player.y,
                z: player.z,
            })
            .collect();
        let mob_griefing = self.game_rules().bool("mob_griefing");
        let mob_drops = self.game_rules().bool("mob_drops");
        let mut fight = std::mem::take(&mut self.end);
        fight.set_mob_griefing(mob_griefing);
        fight.set_mob_drops(mob_drops);
        let mut events = fight.tick(&here, |cell| self.block_state(cell), &mut allocate);
        let dirty = fight.take_dirty();
        self.end = fight;
        events.blocks = self.keep_changed(std::mem::take(&mut events.blocks));
        self.step_end_gateways(&mut events);
        if dirty {
            self.dirty = true;
        }
        events
    }

    /// ¿El chunk `(chunk_x, chunk_z)` no tiene ningún bloque distinto de aire?
    pub fn is_end_chunk_empty(&self, chunk_x: i32, chunk_z: i32) -> bool {
        let terrain_empty = self
            .terrain
            .get(&(chunk_x, chunk_z))
            .is_none_or(|terrain| terrain.sky_tops.iter().all(|&y| y == MIN_Y));
        if !terrain_empty {
            return false;
        }
        if let Some(chunk) = self.chunk_overrides.get(&(chunk_x, chunk_z)) {
            if chunk.values().any(|&s| s != BLOCK_STATE_AIR) {
                return false;
            }
        }
        !self.overrides.iter().any(|(pos, &s)| {
            s != BLOCK_STATE_AIR
                && pos.x.div_euclid(16) == chunk_x
                && pos.z.div_euclid(16) == chunk_z
        })
    }

    pub fn end_gateway_config(&self, cell: BlockCoord) -> Option<GatewayConfig> {
        self.end.gateway_config(cell)
    }

    pub fn set_end_gateway_config(&mut self, cell: BlockCoord, exit: BlockCoord, exact: bool) {
        self.end.set_gateway_config(cell, exit, exact);
        self.dirty = true;
    }

    pub fn trigger_end_gateway_cooldown(&mut self, cell: BlockCoord) -> bool {
        self.end.trigger_gateway_cooldown(cell)
    }

    fn step_end_gateways(&mut self, events: &mut EndEvents) {
        let mut mob_moves = Vec::new();
        for (idx, mob) in self.mobs.iter().enumerate() {
            if !mob.is_alive() || !self.end.can_entity_use_gateway(mob.entity_id) {
                continue;
            }
            let cell = BlockCoord::new(
                mob.x.floor() as i32,
                mob.y.floor() as i32,
                mob.z.floor() as i32,
            );
            if !self.is_simulated(cell) {
                continue;
            }
            let gateway_cell = if super::block_state::is(self.block_state(cell), "end_gateway") {
                Some(cell)
            } else if super::block_state::is(self.block_state(cell.offset((0, 1, 0))), "end_gateway")
            {
                Some(cell.offset((0, 1, 0)))
            } else {
                None
            };
            let Some(gw) = gateway_cell else { continue };
            if let Some(dest) = self.ready_gateway_exit(gw) {
                if self.end.trigger_gateway_cooldown(gw) {
                    self.end.set_entity_gateway_cooldown(mob.entity_id, 40);
                    mob_moves.push((idx, gw, dest));
                }
            }
        }
        for (idx, gw, (dx, dy, dz)) in mob_moves {
            let mob = &mut self.mobs[idx];
            mob.x = dx;
            mob.y = dy;
            mob.z = dz;
            events.gateway_beams.push(gw);
            events.sync.push(EndBody {
                entity_id: mob.entity_id,
                entity_type: 0,
                x: dx,
                y: dy,
                z: dz,
                yaw: mob.yaw,
                pitch: 0.0,
                vx: mob.velocity.0,
                vy: mob.velocity.1,
                vz: mob.velocity.2,
                data: 0,
            });
        }
        let mut drop_moves = Vec::new();
        for (idx, drop) in self.drops.iter().enumerate() {
            if !drop.visible || !self.end.can_entity_use_gateway(drop.entity_id) {
                continue;
            }
            let cell = BlockCoord::new(
                drop.x.floor() as i32,
                drop.y.floor() as i32,
                drop.z.floor() as i32,
            );
            if !self.is_simulated(cell)
                || !super::block_state::is(self.block_state(cell), "end_gateway")
            {
                continue;
            }
            if let Some(dest) = self.ready_gateway_exit(cell) {
                if self.end.trigger_gateway_cooldown(cell) {
                    self.end.set_entity_gateway_cooldown(drop.entity_id, 40);
                    drop_moves.push((idx, cell, dest));
                }
            }
        }
        for (idx, gw, (dx, dy, dz)) in drop_moves {
            let drop = &mut self.drops[idx];
            drop.x = dx;
            drop.y = dy;
            drop.z = dz;
            drop.sent_x = dx;
            drop.sent_y = dy;
            drop.sent_z = dz;
            events.gateway_beams.push(gw);
            events.sync.push(EndBody {
                entity_id: drop.entity_id,
                entity_type: 0,
                x: dx,
                y: dy,
                z: dz,
                yaw: 0.0,
                pitch: 0.0,
                vx: drop.vx,
                vy: drop.vy,
                vz: drop.vz,
                data: 0,
            });
        }
    }

    fn ready_gateway_exit(&self, cell: BlockCoord) -> Option<(f64, f64, f64)> {
        if let Some(cfg) = self.end.gateway_config(cell) {
            if cfg.exact {
                return Some((
                    f64::from(cfg.exit.x) + 0.5,
                    f64::from(cfg.exit.y),
                    f64::from(cfg.exit.z) + 0.5,
                ));
            }
            let chunk = (cfg.exit.x.div_euclid(16), cfg.exit.z.div_euclid(16));
            if self.terrain.contains_key(&chunk) {
                return Some(end_fight::find_exit_position(
                    &|p| self.block_state(p),
                    cfg.exit,
                    false,
                ));
            }
            return None;
        }
        if cell.x.abs() > 320 || cell.z.abs() > 320 {
            return Some((
                f64::from(super::dimensions::end_portal::END_SPAWN.x) + 0.5,
                f64::from(super::dimensions::end_portal::END_SPAWN.y),
                f64::from(super::dimensions::end_portal::END_SPAWN.z) + 0.5,
            ));
        }
        None
    }

    /// ¿Hay un cristal o el dragón ocupando la casilla 1×2×1 de `cell`?
    pub fn end_crystal_space_occupied(&self, cell: BlockCoord) -> bool {
        self.end.crystal_space_occupied(cell)
    }

    /// `DragonEggBlock.teleport`: busca hasta 1000 posiciones en `[-15..15, -7..7, -15..15]`
    /// y mueve el huevo a la primera casilla libre dentro del mundo.
    pub fn teleport_dragon_egg(&mut self, pos: BlockCoord) -> Option<(BlockCoord, i32, i32)> {
        let state = self.block_state(pos);
        if !super::block_state::is(state, "dragon_egg") {
            return None;
        }
        for _ in 0..1000 {
            let dx = self.random_index(16) as i32 - self.random_index(16) as i32;
            let dy = self.random_index(8) as i32 - self.random_index(8) as i32;
            let dz = self.random_index(16) as i32 - self.random_index(16) as i32;
            let test = pos.offset((dx, dy, dz));
            if is_in_world(test.y) && self.block_state(test) == BLOCK_STATE_AIR {
                if self.set_block_state(pos, BLOCK_STATE_AIR) && self.set_block_state(test, state) {
                    let packed = ((dx + 16) << 16) | ((dy + 8) << 8) | (dz + 16);
                    return Some((test, state, packed));
                }
                return None;
            }
        }
        None
    }

    /// `ChorusFruitItem.finishUsingItem` + `LivingEntity.randomTeleport`: hasta 16 intentos en ±8.
    pub fn find_chorus_teleport(&mut self, feet: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
        let min_y = self.dimension.min_y();
        let high_y = min_y + self.dimension.height() - 1;
        let lo_y = min_y + 1;
        for _ in 0..16 {
            let tx = feet.0 + (self.random_unit() - 0.5) * 16.0;
            let ty_offset = (self.random_index(16) as f64) - 8.0;
            let ty = (feet.1 + ty_offset).clamp(f64::from(lo_y), f64::from(high_y));
            let tz = feet.2 + (self.random_unit() - 0.5) * 16.0;
            let bx = tx.floor() as i32;
            let bz = tz.floor() as i32;
            if !self.has_terrain(bx.div_euclid(16), bz.div_euclid(16)) {
                continue;
            }
            let mut by = ty.floor() as i32;
            while by > min_y {
                by -= 1;
                let below = self.block_state(BlockCoord::new(bx, by, bz));
                if below != BLOCK_STATE_AIR && !fluid::is_fluid(below) {
                    let surface_y = f64::from(by + 1);
                    let in_fluid = (by + 1..=by + 2).any(|y_cell| {
                        fluid::is_fluid(self.block_state(BlockCoord::new(bx, y_cell, bz)))
                    });
                    if !in_fluid
                        && self.supports_body(tx, surface_y, tz)
                        && !self.blocks_body(tx, surface_y, tz)
                    {
                        return Some((tx, surface_y, tz));
                    }
                    break;
                }
            }
        }
        None
    }

    /// Coloca un cristal del End en `(x, y, z)` y comprueba si inicia la re-invocación.
    pub fn place_end_crystal(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        mut allocate: impl FnMut() -> i32,
    ) -> EndEvents {
        if self.dimension != Dimension::End {
            return EndEvents::default();
        }
        let mut fight = std::mem::take(&mut self.end);
        let mut events = fight.place_crystal(x, y, z, &|cell| self.block_state(cell), &mut allocate);
        let dirty = fight.take_dirty();
        self.end = fight;
        events.blocks = self.keep_changed(std::mem::take(&mut events.blocks));
        if dirty {
            self.dirty = true;
        }
        events
    }

    /// Intenta recoger aliento del dragón de una nube cercana al jugador.
    pub fn collect_dragon_breath(&mut self, x: f64, y: f64, z: f64) -> Option<(f64, f64, f64)> {
        if self.dimension != Dimension::End {
            return None;
        }
        self.end.collect_breath(x, y, z)
    }

    /// Golpe a un cristal, al dragón o a una bola de fuego. El anuncio sale en el
    /// tic siguiente, cuando el mundo ya no está tomado por la sesión.
    pub fn hit_end(&mut self, entity_id: i32, eye: (f64, f64, f64), damage: f32) -> bool {
        if self.dimension != Dimension::End {
            return false;
        }
        let mut fight = std::mem::take(&mut self.end);
        let landed = fight.hit(entity_id, eye, damage, |cell| self.block_state(cell));
        let dirty = fight.take_dirty();
        self.end = fight;
        if dirty {
            self.dirty = true;
        }
        landed
    }

    /// Golpe de proyectil (flecha o lanzable) al cristal o al dragón del End.
    pub fn hit_end_projectile(
        &mut self,
        entity_id: i32,
        at: (f64, f64, f64),
        damage: f32,
        is_arrow: bool,
    ) -> bool {
        if self.dimension != Dimension::End {
            return false;
        }
        let mut fight = std::mem::take(&mut self.end);
        let landed = fight.hit_projectile(entity_id, at, damage, is_arrow, |cell| self.block_state(cell));
        let dirty = fight.take_dirty();
        self.end = fight;
        if dirty {
            self.dirty = true;
        }
        landed
    }

    /// Cruce de una puerta del End que ya está en `cell`.
    pub fn use_end_gateway(&mut self, cell: BlockCoord) -> Option<GatewayTrip> {
        if self.dimension != Dimension::End || !super::block_state::is(self.block_state(cell), "end_gateway") {
            return None;
        }
        let mut fight = std::mem::take(&mut self.end);
        let mut trip = fight.use_gateway(cell);
        let dirty = fight.take_dirty();
        self.end = fight;
        trip.blocks = self.keep_changed(std::mem::take(&mut trip.blocks));
        if dirty {
            self.dirty = true;
        }
        Some(trip)
    }

    fn keep_changed(&mut self, blocks: Vec<(BlockCoord, i32)>) -> Vec<(BlockCoord, i32)> {
        blocks
            .into_iter()
            .filter(|&(position, state)| self.set_block_state(position, state))
            .collect()
    }

    /// Endermen sobre piedra del End. No salen zombis ni el resto del overworld.
    fn spawn_endermen(
        &mut self,
        players: &[MobTarget],
        allocate: &mut impl FnMut() -> i32,
        events: &mut MobEvents,
    ) {
        if self.difficulty == 0 {
            return;
        }
        let here: Vec<&MobTarget> = players.iter().filter(|player| !player.y.is_nan()).collect();
        if here.is_empty() {
            return;
        }
        // `the_end` solo pone endermen, en grupos de 4, hasta llenar el tope de monstruos.
        let natural = self
            .mobs
            .iter()
            .filter(|mob| mob.kind == MobKind::Enderman && !mob.persistent)
            .count();
        if natural >= 40 || self.random_unit() >= 0.45 {
            return;
        }
        let player = here[self.random_index(here.len())];
        let (origin_x, origin_z) = self.ring_point(player.x, player.z);
        let mut placed = 0;
        for member in 0..4 {
            if natural + placed >= 40 {
                break;
            }
            let x = origin_x + member - 1;
            let z = origin_z + self.random_index(3) as i32 - 1;
            if !self.is_simulated(BlockCoord::new(x, 0, z)) {
                continue;
            }
            let feet = self.motion_blocking_height(x, z);
            let floor = BlockCoord::new(x, feet - 1, z);
            if !super::block_state::is(self.block_state(floor), "end_stone") {
                continue;
            }
            if (0..3).any(|up| self.block_state(floor.offset((0, 1 + up, 0))) != 0) {
                continue;
            }
            let (fx, fz) = (f64::from(x) + 0.5, f64::from(z) + 0.5);
            let crowded = self.mobs.iter().any(|mob| {
                mob.kind == MobKind::Enderman && (mob.x - fx) * (mob.x - fx) + (mob.z - fz) * (mob.z - fz) < 16.0
            });
            if crowded {
                continue;
            }
            let mob = Mob::new(allocate(), MobKind::Enderman, fx, f64::from(feet), fz);
            self.mobs.push(mob);
            events.added.push(mob);
            placed += 1;
        }
    }
}
