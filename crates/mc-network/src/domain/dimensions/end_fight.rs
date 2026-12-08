//! Pelea del dragón del End: cristales sobre los pilares, el dragón, su aliento,
//! las bolas de fuego y la salida que se abre al morir.

use std::collections::HashMap;
use super::end_portal::{self, BEDROCK, END_SPAWN};
use crate::domain::combat::damage::DamageKind;
use crate::domain::combat::packets::{CombatPacket, DataValue};
use crate::domain::heightmap;
use crate::domain::server_packets::{BossEventOperation, ServerPacket};
use crate::domain::worldgen::features_end::end_spikes;
use crate::domain::{block_state, BlockCoord, ClientboundPacket, Uuid};
use mc_commands::domain::text::Text;

include!("end_fight/notes.rs");

pub const DRAGON_TYPE: i32 = 44;
pub const CRYSTAL_TYPE: i32 = 46;
pub const FIREBALL_TYPE: i32 = 38;
const CLOUD_TYPE: i32 = 3;
const DRAGON_HEALTH: f32 = 200.0;
/// Alcance de ataque del servidor (3 de vanilla más margen) hasta la caja.
const CRYSTAL_REACH: f64 = 6.0;
const DRAGON_REACH: f64 = 6.0;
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
    pub data: i32,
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
    pub push: Vec<EndPush>,
    pub sounds: Vec<(&'static str, f64, f64, f64)>,
    pub level_events: Vec<(i32, BlockCoord, i32)>,
    pub global_level_events: Vec<(i32, BlockCoord, i32)>,
    pub particles: Vec<(i32, (f64, f64, f64), (f32, f32, f32), f32, i32)>,
    pub gateway_beams: Vec<BlockCoord>,
    pub xp: Option<(f64, f64, f64, i32)>,
    pub boss: Vec<EndBoss>,
    pub data: Vec<EndData>,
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
struct DragonPart {
    x: f64,
    y: f64,
    z: f64,
    width: f64,
    height: f64,
}

impl DragonPart {
    const fn new(width: f64, height: f64) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            width,
            height,
        }
    }

    fn contains(&self, px: f64, py: f64, pz: f64) -> bool {
        let half = self.width * 0.5;
        px >= self.x - half
            && px <= self.x + half
            && py >= self.y
            && py <= self.y + self.height
            && pz >= self.z - half
            && pz <= self.z + half
    }
}

#[derive(Debug, Clone, Copy)]
struct Dragon {
    id: i32,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    /// Velocidad angular de `EnderDragon.yRotA`, en grados.
    yaw_rate: f32,
    health: f32,
    vx: f64,
    vy: f64,
    vz: f64,
    hurt_time: i32,
    invulnerable: i32,
    last_hurt: f32,
    history: [(f64, f32); 64],
    history_head: usize,
    parts: [DragonPart; 8],
}

#[derive(Debug, Clone, Copy)]
struct Crystal {
    id: i32,
    x: f64,
    y: f64,
    z: f64,
    show_bottom: bool,
    beam: Option<BlockCoord>,
    invulnerable: bool,
    spike: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
struct Fireball {
    id: i32,
    owner: i32,
    x: f64,
    y: f64,
    z: f64,
    vx: f64,
    vy: f64,
    vz: f64,
    ax: f64,
    ay: f64,
    az: f64,
    yaw: f32,
    pitch: f32,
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
    crystals: Vec<Crystal>,
    /// Bit i en 1: el cristal del pilar i sigue en pie.
    mask: u32,
    fireballs: Vec<Fireball>,
    clouds: Vec<Cloud>,
    blasts: Vec<Blast>,
    /// Fase de `EnderDragonPhase`: 0 círculo, 1 disparo, 8 carga, 5 aliento sentado, 9 muriendo.
    phase: u8,
    node: i32,
    clockwise: bool,
    phase_time: i32,
    flame_count: i32,
    flame_cloud_id: Option<i32>,
    charge: i32,
    aim: Option<(f64, f64, f64)>,
    path: Vec<(f64, f64, f64)>,
    path_idx: usize,
    nodes: Option<[(i32, i32, i32); 24]>,
    nearest_crystal: Option<usize>,
    strafe_target: Option<i32>,
    touch_cooldowns: HashMap<i32, i32>,
    phase_changed: bool,
    sitting_damage: f32,
    in_wall: bool,
    dying: bool,
    dying_ticks: i32,
    dead: bool,
    previously_killed: bool,
    appeared: bool,
    exit_built: bool,
    gateways: u8,
    gateway_configs: HashMap<BlockCoord, GatewayConfig>,
    gateway_cooldowns: HashMap<BlockCoord, u32>,
    entity_gateway_cooldowns: HashMap<i32, u32>,
    respawn: Option<(RespawnStage, i32)>,
    respawn_crystals: Vec<i32>,
    mob_griefing: bool,
    mob_drops: bool,
    clock: i32,
    pending: EndEvents,
    changed: bool,
}

impl Default for EndFight {
    fn default() -> Self {
        Self {
            seed: 0,
            dragon: None,
            crystals: Vec::new(),
            mask: ALL_CRYSTALS,
            fireballs: Vec::new(),
            clouds: Vec::new(),
            blasts: Vec::new(),
            phase: 0,
            node: 0,
            clockwise: true,
            phase_time: 0,
            flame_count: 0,
            flame_cloud_id: None,
            charge: 0,
            aim: None,
            path: Vec::new(),
            path_idx: 0,
            nodes: None,
            nearest_crystal: None,
            strafe_target: None,
            touch_cooldowns: HashMap::new(),
            phase_changed: false,
            sitting_damage: 0.0,
            in_wall: false,
            dying: false,
            dying_ticks: 0,
            dead: false,
            previously_killed: false,
            appeared: false,
            exit_built: false,
            gateways: 0,
            gateway_configs: HashMap::new(),
            gateway_cooldowns: HashMap::new(),
            entity_gateway_cooldowns: HashMap::new(),
            respawn: None,
            respawn_crystals: Vec::new(),
            mob_griefing: true,
            mob_drops: true,
            clock: 0,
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
        if dead {
            self.previously_killed = true;
        }
    }

    pub fn restore_previously_killed(&mut self, previously_killed: bool) {
        self.previously_killed = previously_killed;
    }

    pub fn previously_killed(&self) -> bool {
        self.previously_killed
    }

    pub fn set_mob_griefing(&mut self, allow: bool) {
        self.mob_griefing = allow;
    }

    pub fn set_mob_drops(&mut self, allow: bool) {
        self.mob_drops = allow;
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
        self.dragon_hit(id).is_some()
            || self.crystals.iter().any(|crystal| crystal.id == id)
            || self.fireballs.iter().any(|ball| ball.id == id)
    }

    /// El cliente asigna las 8 partes a `id+1 .. id+8` (`EnderDragon.recreateFromPacket`).
    /// Un golpe a la cabeza o a un ala llega con ese id, no con el del cuerpo.
    fn dragon_hit(&self, id: i32) -> Option<i32> {
        let dragon = self.dragon?;
        let part = id - dragon.id;
        (part == 0 || (1..=8).contains(&part)).then_some(dragon.id)
    }

    pub fn bodies(&self) -> Vec<EndBody> {
        let mut bodies = Vec::new();
        if let Some(dragon) = self.dragon {
            bodies.push(dragon_body(dragon));
        }
        for crystal in &self.crystals {
            bodies.push(crystal_body(*crystal));
        }
        for ball in &self.fireballs {
            bodies.push(fireball_body(*ball));
        }
        for cloud in &self.clouds {
            bodies.push(cloud_body(cloud));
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
        self.tick_gateway_cooldowns();
        self.tick_dragon_timers();
        self.flush_blasts(players, &mut events);
        self.clock = self.clock.wrapping_add(1);
        if self.respawn.is_some() {
            self.tick_respawn(&get, allocate, &mut events);
        }
        if self.dead {
            self.open_exit(&get, &mut events);
            return events;
        }
        if !self.appeared && !self.dying {
            if players.is_empty() {
                self.pending = events;
                return EndEvents::default();
            }
            self.spawn_boss(&get, allocate, &mut events);
            self.appeared = true;
        }
        if self.dying {
            self.tick_dying(&get, &mut events);
            if let Some(dragon) = self.dragon {
                events.sync.push(dragon_body(dragon));
            }
            absorb(&mut events, std::mem::take(&mut self.pending));
            return events;
        }
        self.heal(&mut events);
        self.fly(players, &get, allocate, &mut events);
        self.step_clouds(players, &mut events);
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
        self.hit_with_kind(id, eye, damage, false, get)
    }

    /// Golpe de proyectil (flecha o lanzable) al cristal, dragón o bola de fuego.
    pub fn hit_projectile(
        &mut self,
        id: i32,
        at: (f64, f64, f64),
        damage: f32,
        is_arrow: bool,
        get: impl Fn(BlockCoord) -> i32,
    ) -> bool {
        self.hit_with_kind(id, at, damage, is_arrow, get)
    }

    fn hit_with_kind(
        &mut self,
        id: i32,
        eye: (f64, f64, f64),
        damage: f32,
        is_arrow: bool,
        get: impl Fn(BlockCoord) -> i32,
    ) -> bool {
        if let Some(index) = self.crystal_index(id) {
            let crystal = self.crystals[index];
            if !hits_box(eye, (crystal.x, crystal.y, crystal.z), 1.0, 2.0, CRYSTAL_REACH) {
                return false;
            }
            self.destroy_crystal(index, &get);
            return true;
        }
        if let Some(dragon_id) = self.dragon_hit(id) {
            let part = id - dragon_id;
            return self.hurt_dragon(dragon_id, part, eye, damage, is_arrow, &get);
        }
        false
    }
}

include!("end_fight/boss.rs");
include!("end_fight/view.rs");
include!("end_fight/flight.rs");
include!("end_fight/breath.rs");

/// `EndCrystal` tiene su propia caja 2×2; `dragon_at` / `crystal_at` y la destrucción de bloques.
fn is_dragon_transparent(state: i32) -> bool {
    let Some(def) = block_state::block(state) else {
        return true;
    };
    matches!(
        def.name,
        "air" | "cave_air" | "void_air" | "fire" | "soul_fire" | "light"
    )
}

fn is_dragon_immune(state: i32) -> bool {
    let Some(def) = block_state::block(state) else {
        return false;
    };
    matches!(
        def.name,
        "barrier"
            | "bedrock"
            | "end_portal"
            | "end_portal_frame"
            | "end_gateway"
            | "command_block"
            | "repeating_command_block"
            | "chain_command_block"
            | "obsidian"
            | "crying_obsidian"
            | "end_stone"
            | "iron_bars"
            | "respawn_anchor"
            | "reinforced_deepslate"
            | "structure_block"
            | "jigsaw"
            | "moving_piston"
            | "test_block"
            | "test_instance_block"
    )
}

fn dragon_body(dragon: Dragon) -> EndBody {
    EndBody {
        entity_id: dragon.id,
        entity_type: DRAGON_TYPE,
        x: dragon.x,
        y: dragon.y,
        z: dragon.z,
        yaw: dragon.yaw,
        pitch: 0.0,
        vx: dragon.vx,
        vy: dragon.vy,
        vz: dragon.vz,
        data: 0,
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
        data: 0,
    }
}

fn fireball_body(ball: Fireball) -> EndBody {
    EndBody {
        entity_id: ball.id,
        entity_type: FIREBALL_TYPE,
        x: ball.x,
        y: ball.y,
        z: ball.z,
        yaw: ball.yaw,
        pitch: ball.pitch,
        vx: ball.vx,
        vy: ball.vy,
        vz: ball.vz,
        data: ball.owner,
    }
}

fn cloud_body(cloud: &Cloud) -> EndBody {
    EndBody {
        entity_id: cloud.id,
        entity_type: CLOUD_TYPE,
        x: cloud.x,
        y: cloud.y,
        z: cloud.z,
        yaw: 0.0,
        pitch: 0.0,
        vx: 0.0,
        vy: 0.0,
        vz: 0.0,
        data: 0,
    }
}

fn perch_at(get: &impl Fn(BlockCoord) -> i32) -> (f64, f64, f64) {
    match fountain_base(get) {
        Some(base) => (0.5, f64::from(base + 4), 0.5),
        None => (0.5, 68.0, 0.5),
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

/// Distancia del ojo a la caja del cuerpo, no al centro. El dragón mide 16×8 y el
/// cristal 2×2: pegar al borde tiene que contar.
fn hits_box(eye: (f64, f64, f64), origin: (f64, f64, f64), half: f64, height: f64, reach: f64) -> bool {
    let x = eye.0.clamp(origin.0 - half, origin.0 + half);
    let y = eye.1.clamp(origin.1, origin.1 + height);
    let z = eye.2.clamp(origin.2 - half, origin.2 + half);
    distance(eye.0, eye.1, eye.2, x, y, z) <= reach
}

fn absorb(into: &mut EndEvents, extra: EndEvents) {
    into.spawn.extend(extra.spawn);
    into.sync.extend(extra.sync);
    into.remove.extend(extra.remove);
    into.hurt.extend(extra.hurt);
    into.blocks.extend(extra.blocks);
    into.damage.extend(extra.damage);
    into.push.extend(extra.push);
    into.sounds.extend(extra.sounds);
    into.level_events.extend(extra.level_events);
    into.global_level_events.extend(extra.global_level_events);
    into.particles.extend(extra.particles);
    into.gateway_beams.extend(extra.gateway_beams);
    into.boss.extend(extra.boss);
    into.data.extend(extra.data);
    match (&mut into.xp, extra.xp) {
        (Some(existing), Some((_, _, _, add))) => existing.3 += add,
        (None, Some(xp)) => into.xp = Some(xp),
        _ => {}
    }
}

include!("end_fight/exit.rs");

#[cfg(test)]
mod tests {
    use super::*;
include!("end_fight/tests_dragon.rs");
}
