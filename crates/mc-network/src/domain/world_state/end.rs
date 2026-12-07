// El End dentro del mundo: semilla de los pilares, la pelea, los endermen y el
// texto con el que se recuerda si el dragón ya murió.

use super::dimensions::end_fight::{EndBody, EndEvents, EndPlayer, GatewayTrip};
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
        format!(
            "@dragon_dead {}\n@crystals {}\n@gateways {}\n@exit {}\n",
            u8::from(self.end.dragon_dead()),
            self.end.crystal_mask(),
            self.end.gateway_count(),
            u8::from(self.end.exit_built()),
        )
    }

    /// Una línea `@clave valor` de la pelea. `false` si la clave no es suya.
    pub fn apply_end_line(&mut self, rest: &str) -> bool {
        let mut parts = rest.split_whitespace();
        let Some(key) = parts.next() else {
            return false;
        };
        if !matches!(key, "dragon_dead" | "crystals" | "gateways" | "exit") {
            return false;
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
        let mut fight = std::mem::take(&mut self.end);
        let mut events = fight.tick(&here, |cell| self.block_state(cell), &mut allocate);
        let dirty = fight.take_dirty();
        self.end = fight;
        events.blocks = self.keep_changed(std::mem::take(&mut events.blocks));
        if dirty {
            self.dirty = true;
        }
        events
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
