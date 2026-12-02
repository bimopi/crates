//! Pelea del dragón del End: cristales sobre los pilares, el dragón, su aliento,
//! las bolas de fuego y la salida que se abre al morir.

use super::end_portal::{self, BEDROCK, END_SPAWN};
use crate::domain::combat::damage::DamageKind;
use crate::domain::combat::packets::CombatPacket;
use crate::domain::heightmap;
use crate::domain::mobs::ai;
use crate::domain::worldgen::features_end::end_spikes;
use crate::domain::{block_state, BlockCoord, ClientboundPacket, Uuid};

pub const DRAGON_TYPE: i32 = 44;
pub const CRYSTAL_TYPE: i32 = 46;
pub const FIREBALL_TYPE: i32 = 38;
const DRAGON_HEALTH: f32 = 200.0;
const CRYSTAL_REACH: f64 = 5.0;
const DRAGON_REACH: f64 = 12.0;
const ALL_CRYSTALS: u32 = (1 << 10) - 1;

/// Un cuerpo que el cliente tiene que ver: dragón, cristal o bola de fuego.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndBody {
    pub entity_id: i32,
    pub entity_type: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
}

/// Golpe que el tic deja en el buzón de un jugador.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndHit {
    pub player_id: i32,
    pub amount: f32,
    pub kind: DamageKind,
    pub at: (f64, f64, f64),
    pub message: &'static str,
}

/// Lo que cambió en un tic (o en un golpe) y hay que anunciar.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct EndEvents {
    pub spawn: Vec<EndBody>,
    pub sync: Vec<EndBody>,
    pub remove: Vec<i32>,
    pub hurt: Vec<i32>,
    pub blocks: Vec<(BlockCoord, i32)>,
    pub damage: Vec<EndHit>,
    pub sounds: Vec<(&'static str, f64, f64, f64)>,
    pub xp: Option<(f64, f64, f64, i32)>,
}

/// Jugador que está en el End, visto por la pelea.
#[derive(Debug, Clone, Copy)]
pub struct EndPlayer {
    pub id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// A dónde lleva una puerta del End y qué bloques nuevos hay que poner.
#[derive(Debug, Clone, PartialEq)]
pub struct GatewayTrip {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub exact_y: bool,
    pub blocks: Vec<(BlockCoord, i32)>,
}

#[derive(Debug, Clone, Copy)]
struct Dragon {
    id: i32,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    health: f32,
}

#[derive(Debug, Clone, Copy)]
struct Crystal {
    id: i32,
    x: f64,
    y: f64,
    z: f64,
}

#[derive(Debug, Clone, Copy)]
struct Fireball {
    id: i32,
    x: f64,
    y: f64,
    z: f64,
    vx: f64,
    vy: f64,
    vz: f64,
    age: i32,
}

#[derive(Debug, Clone, Copy)]
struct Blast {
    x: f64,
    y: f64,
    z: f64,
    radius: f64,
    amount: f32,
    kind: DamageKind,
    message: &'static str,
}

/// Estado de la pelea. No es una criatura del resto del mundo: así no hay que
/// tocar cada `match` de `MobKind`.
#[derive(Debug)]
pub struct EndFight {
    seed: i64,
    dragon: Option<Dragon>,
    crystals: [Option<Crystal>; 10],
    /// Bit i en 1: el cristal i sigue en pie.
    mask: u32,
    fireballs: Vec<Fireball>,
    blasts: Vec<Blast>,
    dead: bool,
    appeared: bool,
    exit_built: bool,
    gateways: u8,
    clock: i32,
    angle: f64,
    pending: EndEvents,
    changed: bool,
}

impl Default for EndFight {
    fn default() -> Self {
        Self {
            seed: 0,
            dragon: None,
            crystals: [None; 10],
            mask: ALL_CRYSTALS,
            fireballs: Vec::new(),
            blasts: Vec::new(),
            dead: false,
            appeared: false,
            exit_built: false,
            gateways: 0,
            clock: 0,
            angle: 0.0,
            pending: EndEvents::default(),
            changed: false,
        }
    }
}

impl EndFight {
    pub fn set_seed(&mut self, seed: i64) {
        self.seed = seed;
    }

    pub fn restore_dead(&mut self, dead: bool) {
        self.dead = dead;
    }

    pub fn restore_crystals(&mut self, mask: u32) {
        self.mask = mask & ALL_CRYSTALS;
    }

    pub fn restore_gateways(&mut self, count: u8) {
        self.gateways = count.min(20);
    }

    pub fn restore_exit(&mut self, built: bool) {
        self.exit_built = built;
    }

    pub fn dragon_dead(&self) -> bool {
        self.dead
    }

    pub fn crystal_mask(&self) -> u32 {
        self.mask
    }

    pub fn gateway_count(&self) -> u8 {
        self.gateways
    }

    pub fn exit_built(&self) -> bool {
        self.exit_built
    }

    pub fn dragon_health(&self) -> Option<f32> {
        self.dragon.map(|dragon| dragon.health)
    }

    pub fn dragon_anchor(&self) -> Option<(f64, f64, f64)> {
        self.dragon.map(|dragon| (dragon.x, dragon.y, dragon.z))
    }

    pub fn dragon_id(&self) -> Option<i32> {
        self.dragon.map(|dragon| dragon.id)
    }

    pub fn crystals_alive(&self) -> usize {
        self.mask.count_ones() as usize
    }

    pub fn take_dirty(&mut self) -> bool {
        let changed = self.changed;
        self.changed = false;
        changed
    }

    pub fn contains(&self, id: i32) -> bool {
        self.dragon.is_some_and(|dragon| dragon.id == id)
            || self.crystals.iter().flatten().any(|crystal| crystal.id == id)
            || self.fireballs.iter().any(|ball| ball.id == id)
    }

    pub fn bodies(&self) -> Vec<EndBody> {
        let mut bodies = Vec::new();
        if let Some(dragon) = self.dragon {
            bodies.push(dragon_body(dragon));
        }
        for crystal in self.crystals.into_iter().flatten() {
            bodies.push(crystal_body(crystal));
        }
        for ball in &self.fireballs {
            bodies.push(fireball_body(*ball));
        }
        bodies
    }

    /// Un tic. `get` lee bloques; `allocate` pide ids de entidad.
    pub fn tick(
        &mut self,
        players: &[EndPlayer],
        get: impl Fn(BlockCoord) -> i32,
        allocate: &mut impl FnMut() -> i32,
    ) -> EndEvents {
        let mut events = std::mem::take(&mut self.pending);
        self.flush_blasts(players, &mut events);
        if self.dead {
            self.open_exit(&get, &mut events);
            return events;
        }
        if !self.appeared {
            if players.is_empty() {
                self.pending = events;
                return EndEvents::default();
            }
            self.spawn_boss(&get, allocate, &mut events);
            self.appeared = true;
        }
        self.clock = self.clock.wrapping_add(1);
        self.move_dragon(players, &get);
        self.heal();
        self.breath(players, &mut events);
        self.shoot(players, allocate, &mut events);
        self.step_fireballs(players, &get, &mut events);
        if let Some(dragon) = self.dragon {
            events.sync.push(dragon_body(dragon));
        }
        // Lo que reventó una bola de fuego este tic quedó en `pending`.
        absorb(&mut events, std::mem::take(&mut self.pending));
        events
    }

    /// Un golpe del jugador. `false` si no alcanza.
    pub fn hit(
        &mut self,
        id: i32,
        eye: (f64, f64, f64),
        damage: f32,
        get: impl Fn(BlockCoord) -> i32,
    ) -> bool {
        if let Some(index) = self.crystal_index(id) {
            let crystal = self.crystals[index].unwrap();
            if !in_reach(eye, (crystal.x, crystal.y + 1.0, crystal.z), CRYSTAL_REACH) {
                return false;
            }
            self.destroy_crystal(index, &get);
            return true;
        }
        if self.fireballs.iter().any(|ball| ball.id == id) {
            let ball = self.fireballs.iter().find(|ball| ball.id == id).copied().unwrap();
            if !in_reach(eye, (ball.x, ball.y, ball.z), CRYSTAL_REACH) {
                return false;
            }
            self.fireballs.retain(|ball| ball.id != id);
            self.pending.remove.push(id);
            return true;
        }
        let Some(dragon) = self.dragon else {
            return false;
        };
        if dragon.id != id || !in_reach(eye, (dragon.x, dragon.y + 2.0, dragon.z), DRAGON_REACH) {
            return false;
        }
        let health = dragon.health - damage.max(0.0);
        if let Some(dragon) = self.dragon.as_mut() {
            dragon.health = health;
        }
        self.pending.hurt.push(id);
        self.pending.sounds.push((
            "minecraft:entity.ender_dragon.hurt",
            dragon.x,
            dragon.y,
            dragon.z,
        ));
        self.clamp_dragon(&get);
        true
    }
}

include!("end_fight/boss.rs");

fn dragon_body(dragon: Dragon) -> EndBody {
    EndBody {
        entity_id: dragon.id,
        entity_type: DRAGON_TYPE,
        x: dragon.x,
        y: dragon.y,
        z: dragon.z,
        yaw: dragon.yaw,
        pitch: 0.0,
        vx: 0.0,
        vy: 0.0,
        vz: 0.0,
    }
}

fn crystal_body(crystal: Crystal) -> EndBody {
    EndBody {
        entity_id: crystal.id,
        entity_type: CRYSTAL_TYPE,
        x: crystal.x,
        y: crystal.y,
        z: crystal.z,
        yaw: 0.0,
        pitch: 0.0,
        vx: 0.0,
        vy: 0.0,
        vz: 0.0,
    }
}

fn fireball_body(ball: Fireball) -> EndBody {
    EndBody {
        entity_id: ball.id,
        entity_type: FIREBALL_TYPE,
        x: ball.x,
        y: ball.y,
        z: ball.z,
        yaw: ai::yaw_towards(ball.vx, ball.vz),
        pitch: 0.0,
        vx: ball.vx,
        vy: ball.vy,
        vz: ball.vz,
    }
}

fn circle_pose(angle: f64) -> (f64, f64, f64, f32) {
    let x = angle.cos() * 42.0;
    let z = angle.sin() * 42.0;
    let y = 88.0 + (angle * 2.0).sin() * 4.0;
    (x, y, z, ai::yaw_towards(-angle.sin(), angle.cos()))
}

fn perch_at(get: &impl Fn(BlockCoord) -> i32) -> (f64, f64, f64) {
    match fountain_base(get) {
        Some(base) => (0.5, f64::from(base) + 6.0, 0.5),
        None => (0.5, 80.0, 0.5),
    }
}

fn fountain_base(get: &impl Fn(BlockCoord) -> i32) -> Option<i32> {
    let mut found = None;
    for y in 0..250 {
        if (0..4).all(|dy| get(BlockCoord::new(0, y + dy, 0)) == BEDROCK) {
            found = Some(y);
        }
    }
    found
}

fn nearest(players: &[EndPlayer], x: f64, y: f64, z: f64) -> Option<EndPlayer> {
    players.iter().copied().min_by(|left, right| {
        distance(left.x, left.y, left.z, x, y, z)
            .partial_cmp(&distance(right.x, right.y, right.z, x, y, z))
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

fn distance(ax: f64, ay: f64, az: f64, bx: f64, by: f64, bz: f64) -> f64 {
    let (dx, dy, dz) = (ax - bx, ay - by, az - bz);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn in_reach(eye: (f64, f64, f64), at: (f64, f64, f64), reach: f64) -> bool {
    distance(eye.0, eye.1, eye.2, at.0, at.1, at.2) <= reach
}

fn absorb(into: &mut EndEvents, extra: EndEvents) {
    into.spawn.extend(extra.spawn);
    into.sync.extend(extra.sync);
    into.remove.extend(extra.remove);
    into.hurt.extend(extra.hurt);
    into.blocks.extend(extra.blocks);
    into.damage.extend(extra.damage);
    into.sounds.extend(extra.sounds);
    if into.xp.is_none() {
        into.xp = extra.xp;
    }
}

include!("end_fight/exit.rs");

#[cfg(test)]
mod tests {
    use super::*;
include!("end_fight/tests_dragon.rs");
}
