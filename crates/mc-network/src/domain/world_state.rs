use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::flat_world::{default_block_state, BLOCK_STATE_AIR, MIN_Y, SECTION_COUNT, WORLD_HEIGHT};
use super::tnt::PrimedBody;
use super::{weather, BlockCoord, ItemStack, Uuid};

const DROP_LIFETIME_TICKS: u32 = 6_000;
const PICKUP_DELAY_TICKS: u32 = 10;
const PICKUP_DISTANCE_SQUARED: f64 = 4.0;
const MERGE_DISTANCE_SQUARED: f64 = 0.25;
const MAX_STACK: i32 = 64;
const MAX_CATCH_UP_TICKS: u32 = 20;
const GRAVITY: f64 = 0.04;
const AIR_DRAG: f64 = 0.98;
const GROUND_FRICTION: f64 = 0.6;
const POP_VELOCITY: f64 = 0.2;
const PLAYER_HALF_WIDTH: f64 = 0.3;
const PLAYER_HEIGHT: f64 = 1.8;
const ITEM_HALF_WIDTH: f64 = 0.125;
const ITEM_HEIGHT: f64 = 0.25;
/// Evita que apoyar los pies justo en la cara del bloque cuente como intersección.
const BOX_INSET: f64 = 0.001;

#[derive(Debug, Clone, Copy)]
pub struct GroundDrop {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub stack: ItemStack,
    vx: f64,
    vy: f64,
    vz: f64,
    age: u32,
    pickup_delay: u32,
    sent_x: f64,
    sent_y: f64,
    sent_z: f64,
    on_ground: bool,
    visible: bool,
}

impl GroundDrop {
    pub fn new(entity_id: i32, uuid: Uuid, x: f64, y: f64, z: f64, stack: ItemStack) -> Self {
        Self {
            entity_id,
            uuid,
            x,
            y,
            z,
            stack,
            vx: 0.0,
            vy: POP_VELOCITY,
            vz: 0.0,
            age: 0,
            pickup_delay: PICKUP_DELAY_TICKS,
            sent_x: x,
            sent_y: y,
            sent_z: z,
            on_ground: false,
            visible: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RelativeDrop {
    pub entity_id: i32,
    pub delta: (i16, i16, i16),
    pub on_ground: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct AbsoluteDrop {
    pub entity_id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub on_ground: bool,
}

#[derive(Debug, Default, Clone)]
pub struct DropEvents {
    pub removed: Vec<i32>,
    pub stacks: Vec<(i32, ItemStack)>,
    pub relative: Vec<RelativeDrop>,
    pub absolute: Vec<AbsoluteDrop>,
}

/// TNT encendido: su cuerpo se mueve y explota cuando `fuse` llega a cero, en tics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrimedTnt {
    pub entity_id: i32,
    pub body: PrimedBody,
    pub fuse: i32,
}

#[derive(Debug)]
pub struct WorldState {
    overrides: HashMap<BlockCoord, i32>,
    dirty: bool,
    time: i64,
    difficulty: i32,
    /// Clima del mundo: 0 despejado, 1 lluvia, 2 tormenta.
    weather: i32,
    /// Tics que le quedan al clima actual antes de cambiar solo.
    weather_remaining: i32,
    drops: Vec<GroundDrop>,
    simulated_at: Option<Instant>,
    primed: Vec<PrimedTnt>,
}

impl Default for WorldState {
    fn default() -> Self {
        Self {
            overrides: HashMap::new(),
            dirty: false,
            time: 0,
            difficulty: 2,
            weather: weather::CLEAR,
            weather_remaining: weather::duration(weather::CLEAR, 0),
            drops: Vec::new(),
            simulated_at: None,
            primed: Vec::new(),
        }
    }
}

impl WorldState {
    pub fn time(&self) -> i64 {
        self.time
    }

    /// Avanza el reloj del mundo `ticks` tics. Se guarda con el resto del mundo.
    pub fn advance_time(&mut self, ticks: i64) {
        if ticks != 0 {
            self.time += ticks;
            self.dirty = true;
        }
    }

    pub fn set_time(&mut self, ticks: i64) {
        if self.time != ticks {
            self.time = ticks;
            self.dirty = true;
        }
    }

    pub fn difficulty(&self) -> i32 {
        self.difficulty
    }

    pub fn set_difficulty(&mut self, level: i32) {
        let level = level.clamp(0, 3);
        if self.difficulty != level {
            self.difficulty = level;
            self.dirty = true;
        }
    }

    pub fn weather(&self) -> i32 {
        self.weather
    }

    pub fn weather_remaining(&self) -> i32 {
        self.weather_remaining
    }

    pub fn set_weather(&mut self, weather: i32) {
        let weather = weather.clamp(0, 2);
        self.weather_remaining = weather::duration(weather, self.time as u64);
        if self.weather != weather {
            self.weather = weather;
            self.dirty = true;
        }
    }

    /// Avanza un tic el temporizador del clima. Cuando se agota elige el siguiente
    /// clima de la ronda y devuelve `Some`, marcando el mundo como sucio.
    pub fn tick_weather(&mut self) -> Option<i32> {
        self.weather_remaining -= 1;
        if self.weather_remaining > 0 {
            return None;
        }
        let next = weather::next(self.weather, self.time as u64);
        self.weather = next;
        self.weather_remaining = weather::duration(next, self.time as u64);
        self.dirty = true;
        Some(next)
    }

    /// Aplica los ajustes leídos del archivo sin marcar el mundo como sucio.
    pub fn restore_settings(&mut self, time: i64, difficulty: i32, weather: i32) {
        self.time = time;
        self.difficulty = difficulty.clamp(0, 3);
        self.weather = weather.clamp(0, 2);
        self.weather_remaining = weather::duration(self.weather, time as u64);
    }

    pub fn spawn_drop(&mut self, drop: GroundDrop) {
        self.drops.push(drop);
    }

    /// El objeto ya se anunció a los clientes y puede caer y recogerse.
    pub fn reveal_drop(&mut self, entity_id: i32) {
        if let Some(drop) = self
            .drops
            .iter_mut()
            .find(|drop| drop.entity_id == entity_id)
        {
            drop.visible = true;
        }
    }

    pub fn drops(&self) -> Vec<GroundDrop> {
        self.drops
            .iter()
            .copied()
            .filter(|drop| drop.visible)
            .collect()
    }

    pub fn drops_near(&self, x: f64, y: f64, z: f64) -> Vec<GroundDrop> {
        self.drops
            .iter()
            .copied()
            .filter(|drop| drop.visible && drop.pickup_delay == 0)
            .filter(|drop| {
                let dx = drop.x - x;
                let dy = drop.y - (y + 0.5);
                let dz = drop.z - z;
                dx * dx + dy * dy + dz * dz <= PICKUP_DISTANCE_SQUARED
            })
            .collect()
    }

    pub fn remove_drop(&mut self, entity_id: i32) -> Option<GroundDrop> {
        let index = self
            .drops
            .iter()
            .position(|drop| drop.entity_id == entity_id)?;
        Some(self.drops.remove(index))
    }

    /// Enciende un TNT en el centro de `position`, quieto, con `fuse` tics de mecha.
    pub fn prime(&mut self, entity_id: i32, position: BlockCoord, fuse: i32) {
        self.primed.push(PrimedTnt {
            entity_id,
            body: PrimedBody {
                x: f64::from(position.x) + 0.5,
                y: f64::from(position.y),
                z: f64::from(position.z) + 0.5,
                vx: 0.0,
                vy: 0.0,
                vz: 0.0,
                on_ground: false,
            },
            fuse,
        });
    }

    pub fn primed(&self) -> &[PrimedTnt] {
        &self.primed
    }

    pub fn primed_mut(&mut self) -> &mut Vec<PrimedTnt> {
        &mut self.primed
    }

    /// Avanza el mundo como mucho 20 ticks. La primera llamada solo arranca el reloj.
    pub fn step_drops(&mut self, now: Instant) -> DropEvents {
        let Some(last) = self.simulated_at else {
            self.simulated_at = Some(now);
            return DropEvents::default();
        };
        let elapsed = now.saturating_duration_since(last);
        let raw = u32::try_from(elapsed.as_millis() / 50).unwrap_or(MAX_CATCH_UP_TICKS);
        if raw == 0 {
            return DropEvents::default();
        }
        let ticks = raw.min(MAX_CATCH_UP_TICKS);
        self.simulated_at = if raw > MAX_CATCH_UP_TICKS {
            Some(now)
        } else {
            Some(last + Duration::from_millis(u64::from(ticks) * 50))
        };
        let mut events = DropEvents::default();
        for _ in 0..ticks {
            self.simulate_tick(&mut events);
        }
        let removed = events.removed.clone();
        events
            .relative
            .retain(|motion| !removed.contains(&motion.entity_id));
        events
            .absolute
            .retain(|motion| !removed.contains(&motion.entity_id));
        events
            .stacks
            .retain(|(entity_id, _)| !removed.contains(entity_id));
        events
    }

    pub fn blocks_body(&self, x: f64, y: f64, z: f64) -> bool {
        self.box_hits_solid(
            x - PLAYER_HALF_WIDTH + BOX_INSET,
            y + BOX_INSET,
            z - PLAYER_HALF_WIDTH + BOX_INSET,
            x + PLAYER_HALF_WIDTH - BOX_INSET,
            y + PLAYER_HEIGHT - BOX_INSET,
            z + PLAYER_HALF_WIDTH - BOX_INSET,
        )
    }

    /// Hay un bloque sólido justo bajo los pies. Pararse en y=64 cuenta; un salto, no.
    pub fn supports_body(&self, x: f64, y: f64, z: f64) -> bool {
        self.box_hits_solid(
            x - PLAYER_HALF_WIDTH + BOX_INSET,
            y - 0.05,
            z - PLAYER_HALF_WIDTH + BOX_INSET,
            x + PLAYER_HALF_WIDTH - BOX_INSET,
            y,
            z + PLAYER_HALF_WIDTH - BOX_INSET,
        )
    }

    /// El destino y el tramo hasta él caben fuera de los bloques sólidos.
    pub fn passage_clear(&self, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
        let dx = to.0 - from.0;
        let dy = to.1 - from.1;
        let dz = to.2 - from.2;
        let steps = ((dx * dx + dy * dy + dz * dz).sqrt() / 0.3).ceil().max(1.0) as i32;
        for step in 1..=steps {
            let t = f64::from(step) / f64::from(steps);
            if self.blocks_body(from.0 + dx * t, from.1 + dy * t, from.2 + dz * t) {
                return false;
            }
        }
        true
    }

    pub fn placement_hits_body(&self, x: f64, y: f64, z: f64, block: BlockCoord) -> bool {
        let min_x = x - PLAYER_HALF_WIDTH + BOX_INSET;
        let min_y = y + BOX_INSET;
        let min_z = z - PLAYER_HALF_WIDTH + BOX_INSET;
        let max_x = x + PLAYER_HALF_WIDTH - BOX_INSET;
        let max_y = y + PLAYER_HEIGHT - BOX_INSET;
        let max_z = z + PLAYER_HALF_WIDTH - BOX_INSET;
        let block_x = f64::from(block.x);
        let block_y = f64::from(block.y);
        let block_z = f64::from(block.z);
        min_x < block_x + 1.0
            && max_x > block_x
            && min_y < block_y + 1.0
            && max_y > block_y
            && min_z < block_z + 1.0
            && max_z > block_z
    }

    pub fn block_state(&self, position: BlockCoord) -> i32 {
        self.overrides
            .get(&position)
            .copied()
            .unwrap_or_else(|| default_block_state(position.y))
    }

    pub fn set_block_state(&mut self, position: BlockCoord, state: i32) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        if self.block_state(position) == state {
            return false;
        }
        self.overrides.insert(position, state);
        self.dirty = true;
        true
    }

    pub fn restore_block_state(&mut self, position: BlockCoord, state: i32) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        self.overrides.insert(position, state);
        true
    }

    pub fn overrides(&self) -> impl Iterator<Item = (BlockCoord, i32)> + '_ {
        self.overrides
            .iter()
            .map(|(position, state)| (*position, *state))
    }

    /// ¿El chunk tiene algún bloque cambiado? Sólo esos necesitan calcular su luz.
    pub fn chunk_is_edited(&self, chunk_x: i32, chunk_z: i32) -> bool {
        self.overrides.keys().any(|position| {
            position.x >> 4 == chunk_x && position.z >> 4 == chunk_z
        })
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn chunk_block_states(&self, chunk_x: i32, chunk_z: i32) -> Vec<i32> {
        let mut states = Vec::with_capacity(SECTION_COUNT * 4096);
        for section in 0..SECTION_COUNT as i32 {
            for local_y in 0..16 {
                for local_z in 0..16 {
                    for local_x in 0..16 {
                        let position = BlockCoord::new(
                            chunk_x * 16 + local_x,
                            MIN_Y + section * 16 + local_y,
                            chunk_z * 16 + local_z,
                        );
                        states.push(self.block_state(position));
                    }
                }
            }
        }
        states
    }

    fn simulate_tick(&mut self, events: &mut DropEvents) {
        let mut expired = Vec::new();
        for index in 0..self.drops.len() {
            if !self.drops[index].visible {
                continue;
            }
            if self.drops[index].pickup_delay > 0 {
                self.drops[index].pickup_delay -= 1;
            }
            self.drops[index].age = self.drops[index].age.saturating_add(1);
            if self.drops[index].age >= DROP_LIFETIME_TICKS {
                expired.push(self.drops[index].entity_id);
                continue;
            }
            let drop = self.drops[index];
            let stepped = step_item(drop, |position| self.is_solid(position));
            let from = (drop.sent_x, drop.sent_y, drop.sent_z);
            let to = (stepped.x, stepped.y, stepped.z);
            self.drops[index].x = stepped.x;
            self.drops[index].y = stepped.y;
            self.drops[index].z = stepped.z;
            self.drops[index].vx = stepped.vx;
            self.drops[index].vy = stepped.vy;
            self.drops[index].vz = stepped.vz;
            self.drops[index].on_ground = stepped.on_ground;
            match linear_delta(from, to) {
                Some((0, 0, 0)) => {}
                Some(delta) => {
                    self.drops[index].sent_x = stepped.x;
                    self.drops[index].sent_y = stepped.y;
                    self.drops[index].sent_z = stepped.z;
                    events.relative.push(RelativeDrop {
                        entity_id: drop.entity_id,
                        delta,
                        on_ground: stepped.on_ground,
                    });
                }
                None => {
                    self.drops[index].sent_x = stepped.x;
                    self.drops[index].sent_y = stepped.y;
                    self.drops[index].sent_z = stepped.z;
                    events.absolute.push(AbsoluteDrop {
                        entity_id: drop.entity_id,
                        x: stepped.x,
                        y: stepped.y,
                        z: stepped.z,
                        on_ground: stepped.on_ground,
                    });
                }
            }
        }
        if !expired.is_empty() {
            self.drops.retain(|drop| !expired.contains(&drop.entity_id));
            events.removed.extend(expired);
        }
        self.merge_drops(events);
    }

    fn merge_drops(&mut self, events: &mut DropEvents) {
        let mut index = 0;
        while index < self.drops.len() {
            if !self.drops[index].visible || self.drops[index].stack.is_empty() {
                index += 1;
                continue;
            }
            let mut other = index + 1;
            while other < self.drops.len() {
                if !self.drops[other].visible
                    || self.drops[index].stack.item_id != self.drops[other].stack.item_id
                    || self.drops[other].stack.is_empty()
                {
                    other += 1;
                    continue;
                }
                let dx = self.drops[index].x - self.drops[other].x;
                let dy = self.drops[index].y - self.drops[other].y;
                let dz = self.drops[index].z - self.drops[other].z;
                if dx * dx + dy * dy + dz * dz > MERGE_DISTANCE_SQUARED {
                    other += 1;
                    continue;
                }
                let room = MAX_STACK - self.drops[index].stack.count;
                if room <= 0 {
                    other += 1;
                    continue;
                }
                let moved = room.min(self.drops[other].stack.count);
                self.drops[index].stack.count += moved;
                self.drops[other].stack.count -= moved;
                let survivor = (self.drops[index].entity_id, self.drops[index].stack);
                events.stacks.push(survivor);
                if self.drops[other].stack.count <= 0 {
                    events.removed.push(self.drops[other].entity_id);
                    self.drops.remove(other);
                } else {
                    events
                        .stacks
                        .push((self.drops[other].entity_id, self.drops[other].stack));
                    other += 1;
                }
            }
            index += 1;
        }
    }

    fn is_solid(&self, position: BlockCoord) -> bool {
        is_in_world(position.y) && self.block_state(position) != BLOCK_STATE_AIR
    }

    fn box_hits_solid(
        &self,
        min_x: f64,
        min_y: f64,
        min_z: f64,
        max_x: f64,
        max_y: f64,
        max_z: f64,
    ) -> bool {
        if max_x <= min_x || max_y <= min_y || max_z <= min_z {
            return false;
        }
        let x0 = min_x.floor() as i32;
        let y0 = min_y.floor() as i32;
        let z0 = min_z.floor() as i32;
        let x1 = (max_x - 1e-9).floor() as i32;
        let y1 = (max_y - 1e-9).floor() as i32;
        let z1 = (max_z - 1e-9).floor() as i32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if self.is_solid(BlockCoord::new(x, y, z)) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

pub fn is_in_world(y: i32) -> bool {
    y >= MIN_Y && y < MIN_Y + WORLD_HEIGHT as i32
}

struct SteppedItem {
    x: f64,
    y: f64,
    z: f64,
    vx: f64,
    vy: f64,
    vz: f64,
    on_ground: bool,
}

fn step_item(drop: GroundDrop, solid: impl Fn(BlockCoord) -> bool) -> SteppedItem {
    let mut vy = drop.vy - GRAVITY;
    let mut nx = drop.x + drop.vx;
    let mut ny = drop.y + vy;
    let mut nz = drop.z + drop.vz;
    let mut vx = drop.vx;
    let mut vz = drop.vz;
    let mut on_ground = false;
    if item_hits(nx, drop.y, drop.z, &solid) {
        nx = drop.x;
        vx = 0.0;
    }
    if item_hits(nx, drop.y, nz, &solid) {
        nz = drop.z;
        vz = 0.0;
    }
    if vy < 0.0 {
        if let Some(top) = floor_crossed(nx, nz, drop.y, ny, &solid) {
            ny = top;
            vy = 0.0;
            on_ground = true;
        }
    } else if item_hits(nx, ny, nz, &solid) {
        ny = drop.y;
        vy = 0.0;
    }
    vx *= AIR_DRAG;
    vy *= AIR_DRAG;
    vz *= AIR_DRAG;
    if on_ground || supported(nx, ny, nz, &solid) {
        on_ground = true;
        vx *= GROUND_FRICTION;
        vz *= GROUND_FRICTION;
        if vy < 0.0 {
            vy = 0.0;
        }
    }
    if vx.abs() < 1e-4 {
        vx = 0.0;
    }
    if vy.abs() < 1e-4 {
        vy = 0.0;
    }
    if vz.abs() < 1e-4 {
        vz = 0.0;
    }
    SteppedItem {
        x: nx,
        y: ny,
        z: nz,
        vx,
        vy,
        vz,
        on_ground,
    }
}

fn item_hits(x: f64, y: f64, z: f64, solid: &impl Fn(BlockCoord) -> bool) -> bool {
    box_hits(
        x - ITEM_HALF_WIDTH + BOX_INSET,
        y + BOX_INSET,
        z - ITEM_HALF_WIDTH + BOX_INSET,
        x + ITEM_HALF_WIDTH - BOX_INSET,
        y + ITEM_HEIGHT - BOX_INSET,
        z + ITEM_HALF_WIDTH - BOX_INSET,
        solid,
    )
}

fn supported(x: f64, y: f64, z: f64, solid: &impl Fn(BlockCoord) -> bool) -> bool {
    box_hits(
        x - ITEM_HALF_WIDTH + BOX_INSET,
        y - 0.05,
        z - ITEM_HALF_WIDTH + BOX_INSET,
        x + ITEM_HALF_WIDTH - BOX_INSET,
        y,
        z + ITEM_HALF_WIDTH - BOX_INSET,
        solid,
    )
}

fn floor_crossed(
    x: f64,
    z: f64,
    y: f64,
    next_y: f64,
    solid: &impl Fn(BlockCoord) -> bool,
) -> Option<f64> {
    if next_y >= y {
        return None;
    }
    let start = (y + BOX_INSET).floor() as i32;
    let end = (next_y + BOX_INSET).floor() as i32;
    let mut layer = start;
    let limit = end.max(MIN_Y - 1);
    while layer >= limit {
        if footprint_hits(x, z, layer, solid) {
            let top = f64::from(layer + 1);
            if next_y < top && top <= y + BOX_INSET {
                return Some(top);
            }
        }
        if layer == i32::MIN {
            break;
        }
        layer -= 1;
    }
    None
}

fn footprint_hits(x: f64, z: f64, layer: i32, solid: &impl Fn(BlockCoord) -> bool) -> bool {
    let min_x = x - ITEM_HALF_WIDTH + BOX_INSET;
    let max_x = x + ITEM_HALF_WIDTH - BOX_INSET;
    let min_z = z - ITEM_HALF_WIDTH + BOX_INSET;
    let max_z = z + ITEM_HALF_WIDTH - BOX_INSET;
    let x0 = min_x.floor() as i32;
    let x1 = (max_x - 1e-9).floor() as i32;
    let z0 = min_z.floor() as i32;
    let z1 = (max_z - 1e-9).floor() as i32;
    for block_x in x0..=x1 {
        for block_z in z0..=z1 {
            if solid(BlockCoord::new(block_x, layer, block_z)) {
                return true;
            }
        }
    }
    false
}

fn box_hits(
    min_x: f64,
    min_y: f64,
    min_z: f64,
    max_x: f64,
    max_y: f64,
    max_z: f64,
    solid: &impl Fn(BlockCoord) -> bool,
) -> bool {
    if max_x <= min_x || max_y <= min_y || max_z <= min_z {
        return false;
    }
    let x0 = min_x.floor() as i32;
    let y0 = min_y.floor() as i32;
    let z0 = min_z.floor() as i32;
    let x1 = (max_x - 1e-9).floor() as i32;
    let y1 = (max_y - 1e-9).floor() as i32;
    let z1 = (max_z - 1e-9).floor() as i32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                if solid(BlockCoord::new(x, y, z)) {
                    return true;
                }
            }
        }
    }
    false
}

fn linear_delta(from: (f64, f64, f64), to: (f64, f64, f64)) -> Option<(i16, i16, i16)> {
    let dx = encode_block(to.0) - encode_block(from.0);
    let dy = encode_block(to.1) - encode_block(from.1);
    let dz = encode_block(to.2) - encode_block(from.2);
    Some((
        i16::try_from(dx).ok()?,
        i16::try_from(dy).ok()?,
        i16::try_from(dz).ok()?,
    ))
}

fn encode_block(coord: f64) -> i64 {
    (coord * 4096.0 + 0.5).floor() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uuid(n: u32) -> Uuid {
        Uuid::from_u128(u128::from(n))
    }

    fn revealed(world: &mut WorldState, entity_id: i32, x: f64, y: f64, z: f64, stack: ItemStack) {
        world.spawn_drop(GroundDrop::new(
            entity_id,
            uuid(entity_id as u32),
            x,
            y,
            z,
            stack,
        ));
        world.reveal_drop(entity_id);
    }

    #[test]
    fn the_clock_advances_and_is_saved() {
        let mut world = WorldState::default();
        assert!(!world.take_dirty());
        world.advance_time(20);
        assert_eq!(world.time(), 20);
        assert!(world.take_dirty());
        world.advance_time(0);
        assert!(!world.take_dirty());
    }

    #[test]
    fn the_weather_advances_when_its_timer_runs_out() {
        let mut world = WorldState::default();
        let before = world.weather();
        let remaining = world.weather_remaining();
        assert!(remaining > 0);
        for _ in 0..remaining - 1 {
            assert_eq!(world.tick_weather(), None);
        }
        assert!(!world.take_dirty());
        let next = world.tick_weather().expect("el clima cambia al agotarse");
        assert_ne!(next, before);
        assert!(world.take_dirty());
        assert!(world.weather_remaining() > 0);
    }

    #[test]
    fn repeating_a_block_does_not_mark_the_world_dirty() {
        let mut world = WorldState::default();
        assert!(!world.set_block_state(BlockCoord::new(0, 64, 0), 0));
        assert!(world.set_block_state(BlockCoord::new(0, 63, 0), 0));
        assert!(world.take_dirty());
        assert!(!world.set_block_state(BlockCoord::new(0, 63, 0), 0));
        assert!(!world.take_dirty());
    }

    #[test]
    fn feet_on_the_floor_are_clear_and_a_body_inside_stone_is_not() {
        let world = WorldState::default();
        assert!(!world.blocks_body(0.5, 64.0, 0.5));
        assert!(world.supports_body(0.5, 64.0, 0.5));
        assert!(!world.supports_body(0.5, 64.2, 0.5));
        assert!(!world.supports_body(0.5, 70.0, 0.5));
        assert!(world.blocks_body(0.5, 63.5, 0.5));
        assert!(world.passage_clear((0.5, 64.0, 0.5), (0.5, 70.0, 0.5)));
        assert!(!world.passage_clear((0.5, 64.0, 0.5), (0.5, 50.0, 0.5)));
        assert!(world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(0, 64, 0)));
        assert!(world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(0, 65, 0)));
        assert!(!world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(1, 64, 0)));
        assert!(!world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(0, 66, 0)));
    }

    #[test]
    fn a_wall_blocks_the_segment_even_if_both_ends_are_clear() {
        let mut world = WorldState::default();
        assert!(world.set_block_state(BlockCoord::new(1, 64, 0), BLOCK_STATE_AIR + 1));
        assert!(world.set_block_state(BlockCoord::new(1, 65, 0), BLOCK_STATE_AIR + 1));
        assert!(!world.blocks_body(0.5, 64.0, 0.5));
        assert!(!world.blocks_body(2.5, 64.0, 0.5));
        assert!(!world.passage_clear((0.5, 64.0, 0.5), (2.5, 64.0, 0.5)));
    }

    #[test]
    fn the_clock_steps_once_and_caps_a_long_pause() {
        let mut world = WorldState::default();
        let start = Instant::now();
        assert!(world.step_drops(start).relative.is_empty());
        revealed(&mut world, 7, 0.5, 200.0, 0.5, ItemStack::one(2));
        let jumped = world.step_drops(start + Duration::from_secs(10));
        assert!(jumped.relative.len() + jumped.absolute.len() <= 20);
        let y = world.drops()[0].y;
        assert!(y > 170.0, "y={y}");
        let again = world.step_drops(start + Duration::from_secs(10));
        assert!(again.relative.is_empty() && again.absolute.is_empty());
        assert!(!world.take_dirty());
    }

    #[test]
    fn a_drop_falls_onto_the_floor_then_rests() {
        let mut world = WorldState::default();
        let mut now = Instant::now();
        world.step_drops(now);
        revealed(&mut world, 8, 0.5, 70.0, 0.5, ItemStack::one(2));
        let mut rested = false;
        for _ in 0..40 {
            now += Duration::from_millis(1_000);
            let events = world.step_drops(now);
            let y = world.drops()[0].y;
            if (y - 64.0).abs() < 0.02 && events.relative.is_empty() && events.absolute.is_empty() {
                rested = true;
                break;
            }
        }
        assert!(rested, "y={}", world.drops()[0].y);
        now += Duration::from_millis(1_000);
        let events = world.step_drops(now);
        assert!(events.relative.is_empty() && events.absolute.is_empty());
        assert!((world.drops()[0].y - 64.0).abs() < 0.02);
        assert!(!world.take_dirty());
    }

    #[test]
    fn pickup_waits_ten_ticks_and_matching_stacks_merge() {
        let mut world = WorldState::default();
        let mut now = Instant::now();
        world.step_drops(now);
        revealed(&mut world, 4, 0.5, 64.0, 0.5, ItemStack::one(2));
        revealed(&mut world, 5, 0.5, 64.0, 0.5, ItemStack::one(2));
        revealed(&mut world, 6, 0.5, 64.0, 0.5, ItemStack::one(3));
        assert!(world.drops_near(0.5, 64.0, 0.5).is_empty());
        now += Duration::from_millis(50);
        let events = world.step_drops(now);
        assert_eq!(world.drops().len(), 2);
        assert!(events.removed.contains(&5));
        assert_eq!(
            world
                .drops()
                .iter()
                .find(|drop| drop.entity_id == 4)
                .unwrap()
                .stack
                .count,
            2
        );
        for _ in 0..8 {
            now += Duration::from_millis(50);
            world.step_drops(now);
        }
        assert!(world.drops_near(0.5, 64.0, 0.5).is_empty());
        now += Duration::from_millis(50);
        world.step_drops(now);
        let near = world.drops_near(0.5, 64.0, 0.5);
        assert_eq!(near.len(), 2);
    }

    #[test]
    fn a_full_stack_does_not_absorb_another() {
        let mut world = WorldState::default();
        let mut now = Instant::now();
        world.step_drops(now);
        let mut full = ItemStack::one(2);
        full.count = 64;
        revealed(&mut world, 1, 2.5, 80.0, 2.5, full);
        revealed(&mut world, 2, 2.5, 80.0, 2.5, ItemStack::one(2));
        now += Duration::from_millis(50);
        world.step_drops(now);
        assert_eq!(world.drops().len(), 2);
    }

    #[test]
    fn priming_puts_the_body_at_the_centre_of_the_block() {
        let mut world = WorldState::default();
        world.prime(3, BlockCoord::new(2, 64, -1), 80);
        assert_eq!(world.primed().len(), 1);
        let primed = world.primed()[0];
        assert_eq!(primed.entity_id, 3);
        assert_eq!(primed.fuse, 80);
        assert_eq!(
            primed.body,
            PrimedBody {
                x: 2.5,
                y: 64.0,
                z: -0.5,
                vx: 0.0,
                vy: 0.0,
                vz: 0.0,
                on_ground: false,
            }
        );
    }

    #[test]
    fn the_fuse_is_counted_down_by_the_caller() {
        let mut world = WorldState::default();
        world.prime(1, BlockCoord::new(0, 64, 0), 2);
        world.prime(2, BlockCoord::new(5, 64, 5), 1);
        for primed in world.primed_mut().iter_mut() {
            primed.fuse -= 1;
        }
        assert_eq!(world.primed()[0].fuse, 1);
        assert_eq!(world.primed()[1].fuse, 0);
    }

    #[test]
    fn drops_despawn_after_five_minutes() {
        let mut world = WorldState::default();
        let mut now = Instant::now();
        world.step_drops(now);
        revealed(&mut world, 9, 0.5, 64.0, 0.5, ItemStack::one(2));
        for _ in 0..300 {
            now += Duration::from_millis(1_000);
            world.step_drops(now);
        }
        assert!(world.drops().is_empty());
    }
}
