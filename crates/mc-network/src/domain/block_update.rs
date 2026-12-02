//! El paso de la simulación de bloques: avisos a los vecinos de lo que cambió
//! (`neighborChanged` y `updateShape`), ticks programados y el reparto a cada
//! mecánica (redstone, pistones, fuego, plantas y hojas).
//!
//! Un cambio en `p` avisa a sus seis vecinos (con `from = p`, que usan las hojas,
//! el fuego y el observador) y a los vecinos de estos (con `from = None`), que es
//! hasta donde llega la señal fuerte de redstone a través de un bloque.

use std::collections::HashSet;
use std::sync::OnceLock;

use super::block_state::{self, tag, BlockDef};
use super::facing::Facing;
use super::fire;
use super::flat_world::BLOCK_STATE_AIR;
use super::level::BlockLevel;
use super::random_tick;
use super::redstone::{self, components, piston};
use super::BlockCoord;

/// Rondas de avisos por paso: corta los bucles (relojes de observadores, pistones
/// que se alimentan a sí mismos) en vez de colgar el tic.
const MAX_ROUNDS: usize = 64;
/// Ticks programados que corren como mucho en un tic (`LevelTicks` usa 65536).
const MAX_TICKS_PER_STEP: usize = 65_536;

/// ¿Reacciona el bloque a algo? Los que no (piedra, tierra, aire...) se descartan
/// con una búsqueda en vez de pasar por cada mecánica.
fn reacts(state: i32) -> bool {
    static TABLE: OnceLock<Vec<bool>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut table = Vec::new();
        let mut index = 0;
        while let Some(block) = block_state::by_index(index) {
            table.push(block_reacts(block));
            index += 1;
        }
        table
    });
    block_state::block(state)
        .is_some_and(|block| table.get(block.index()).copied().unwrap_or(false))
}

fn block_reacts(block: &BlockDef) -> bool {
    let state = block.default;
    matches!(
        block.name,
        "redstone_lamp"
            | "redstone_torch"
            | "redstone_wall_torch"
            | "repeater"
            | "comparator"
            | "redstone_wire"
            | "observer"
            | "lever"
            | "tnt"
            | "dispenser"
            | "dropper"
            | "piston"
            | "sticky_piston"
            | "piston_head"
            | "fire"
            | "soul_fire"
            | "sugar_cane"
            | "cactus"
            | "bamboo"
            | "bamboo_sapling"
            | "attached_melon_stem"
            | "attached_pumpkin_stem"
    ) || block.name.ends_with("_sapling")
        || [
            tag::BUTTONS,
            tag::PRESSURE_PLATES,
            tag::DOORS,
            tag::TRAPDOORS,
            tag::FENCE_GATES,
            tag::LEAVES,
        ]
        .iter()
        .any(|members| block_state::in_tag(state, members))
}

/// El bloque de `position` cambió (`onPlace`).
pub fn placed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) {
    let state = level.state(position);
    if state == BLOCK_STATE_AIR || !reacts(state) {
        return;
    }
    let _ = components::placed(level, position)
        || piston::check_parts(level, position)
        || fire::placed(level, position)
        || random_tick::placed(level, position);
}

/// Un vecino de `position` cambió. `from` es el vecino directo, si lo es.
pub fn neighbor_changed<L: BlockLevel + ?Sized>(
    level: &mut L,
    position: BlockCoord,
    from: Option<BlockCoord>,
) {
    let state = level.state(position);
    if state == BLOCK_STATE_AIR || !reacts(state) {
        return;
    }
    let _ = components::neighbor_changed(level, position, from)
        || piston::check_parts(level, position)
        || fire::neighbor_changed(level, position, from)
        || random_tick::neighbor_changed(level, position, from);
}

/// Tick programado del bloque de `position`.
pub fn scheduled_tick<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) {
    let _ = components::tick(level, position)
        || fire::tick(level, position)
        || random_tick::scheduled_tick(level, position);
}

/// Avisa a los vecinos de todo lo que cambió, en rondas, hasta que deja de cambiar.
pub fn process_changes<L: BlockLevel + ?Sized>(level: &mut L) {
    // El polvo que ya recalculó una red no vuelve a recorrerla en este paso.
    let mut settled_wire: HashSet<BlockCoord> = HashSet::new();
    for _ in 0..MAX_ROUNDS {
        let drained = piston::drain_events(level);
        let changes = level.sim().take_changes();
        if changes.is_empty() {
            if drained {
                continue;
            }
            return;
        }
        for &position in &changes {
            if settled_wire.contains(&position) {
                continue;
            }
            let wire = redstone::refresh_view(position, &components::View(&*level));
            for change in wire {
                if level.set(change.position, change.state) {
                    settled_wire.insert(change.position);
                }
            }
        }
        let mut distant = HashSet::new();
        for &position in &changes {
            placed(level, position);
            for dir in Facing::ALL {
                neighbor_changed(level, dir.step(position), Some(position));
            }
            for dir in Facing::ALL {
                let near = dir.step(position);
                for second in Facing::ALL {
                    if second == dir.opposite() {
                        continue;
                    }
                    let far = second.step(near);
                    let direct = far.x.abs_diff(position.x)
                        + far.y.abs_diff(position.y)
                        + far.z.abs_diff(position.z)
                        == 1;
                    if !direct && distant.insert(far) {
                        neighbor_changed(level, far, None);
                    }
                }
            }
        }
    }
}

/// Un tic de la simulación: avisos pendientes, ticks programados vencidos y los
/// avisos que estos produzcan.
pub fn run_tick<L: BlockLevel + ?Sized>(level: &mut L) {
    level.sim().game_time += 1;
    process_changes(level);
    let now = level.game_time();
    let due = level.sim().ticks.take_due(now, MAX_TICKS_PER_STEP);
    for (position, block) in due {
        // Lejos de todo jugador el tick espera. Se reprograma un segundo después
        // para no vaciar la cola ni recorrerla entera cada tic.
        if !level.simulates(position) {
            level.sim().ticks.schedule(
                position,
                block,
                now.saturating_add(20),
                super::scheduled_ticks::priority::NORMAL,
            );
            continue;
        }
        // Como vanilla: solo corre si en la casilla sigue el mismo bloque.
        let current = block_state::block(level.state(position)).map(|def| def.index() as u16);
        if current != Some(block) {
            continue;
        }
        scheduled_tick(level, position);
        process_changes(level);
    }
    piston::tick_moving(level);
    process_changes(level);
}
