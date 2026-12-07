//! Lo que la simulación de bloques necesita del mundo (`ServerLevel` de vanilla):
//! leer y cambiar bloques, la luz, el clima y la cola de ticks. El mundo real y
//! el de los tests implementan el mismo trait, así cada mecánica se prueba sola.

use super::block_state;
use super::flat_world::{BLOCK_STATE_AIR, MIN_Y, WORLD_HEIGHT};
use super::scheduled_ticks::{BlockSimulation, TickRandom};
use super::BlockCoord;

pub trait BlockLevel {
    fn state(&self, position: BlockCoord) -> i32;
    /// Cambia el bloque. Si cambió, sus vecinos se avisan en el siguiente paso.
    fn set(&mut self, position: BlockCoord, state: i32) -> bool;
    fn sim(&mut self) -> &mut BlockSimulation;
    fn sim_ref(&self) -> &BlockSimulation;
    /// Luz de cielo y de bloque sin oscurecer (`getBrightness`), de 0 a 15.
    fn light(&mut self, position: BlockCoord) -> (u8, u8);
    /// Lo que la hora y el clima restan a la luz del cielo (`skyDarken`).
    fn sky_darken(&self) -> i32;
    fn is_raining(&self) -> bool;
    /// ¿Llueve sobre esta casilla? Cielo abierto y bioma con lluvia (`isRainingAt`).
    fn raining_at(&self, position: BlockCoord) -> bool;
    fn difficulty(&self) -> i32;
    /// Entidades que pisan la casilla: todas y solo las vivas (para las placas).
    fn entities_on(&self, _position: BlockCoord) -> (u32, u32) {
        (0, 0)
    }
    /// ¿El bioma quema antes el fuego? (`INCREASED_FIRE_BURNOUT`: junglas, pantanos...)
    fn increased_fire_burnout(&self, _position: BlockCoord) -> bool {
        false
    }

    /// Dimensión en la que corre esta simulación (para infiniburn, hielo en el Nether...).
    fn dimension(&self) -> super::dimensions::Dimension {
        super::dimensions::Dimension::Overworld
    }

    /// `ServerLevel.canSpreadFireAround`: regla `fire_spread_radius_around_player`.
    fn can_spread_fire_around(&self, _position: BlockCoord) -> bool {
        true
    }

    /// Regla `tnt_explodes`: con ella apagada el TNT no se enciende ni detona.
    fn tnt_explodes(&self) -> bool {
        true
    }

    fn in_world(&self, position: BlockCoord) -> bool {
        (MIN_Y..MIN_Y + WORLD_HEIGHT as i32).contains(&position.y)
    }

    /// ¿Esta casilla está a `simulation-distance` de algún jugador? El mundo real
    /// lo acota; los tests, si no dicen otra cosa, simulan todo.
    fn simulates(&self, _position: BlockCoord) -> bool {
        true
    }

    fn random(&mut self) -> &mut TickRandom {
        &mut self.sim().random
    }

    fn game_time(&self) -> i64 {
        self.sim_ref().game_time
    }

    /// Programa el tick del bloque que hay ahora en `position`.
    fn schedule(&mut self, position: BlockCoord, delay: i32, priority: i8) {
        let Some(block) = block_state::block(self.state(position)) else {
            return;
        };
        let due = self.game_time() + i64::from(delay.max(1));
        let index = block.index() as u16;
        self.sim().ticks.schedule(position, index, due, priority);
    }

    /// ¿Hay un tick pendiente del bloque que hay ahora en `position`?
    fn is_scheduled(&self, position: BlockCoord) -> bool {
        block_state::block(self.state(position))
            .is_some_and(|block| self.sim_ref().ticks.has(position, block.index() as u16))
    }

    /// Avisa a los vecinos de `position` sin cambiar el bloque (`updateNeighborsAt`).
    fn notify(&mut self, position: BlockCoord) {
        self.sim().note_change(position);
    }

    /// Quita el bloque y, si `drop_loot`, deja que suelte su botín (`destroyBlock`).
    fn destroy(&mut self, position: BlockCoord, drop_loot: bool) -> bool {
        let old = self.state(position);
        if !self.set(position, BLOCK_STATE_AIR) {
            return false;
        }
        if drop_loot {
            self.sim().broken.push((position, old));
        }
        true
    }

    /// Quita el TNT y lo enciende con esta mecha (`TntBlock.prime`).
    fn prime_tnt(&mut self, position: BlockCoord, fuse: i32) {
        if !self.tnt_explodes() {
            return;
        }
        if self.set(position, BLOCK_STATE_AIR) {
            self.sim().primed.push((position, fuse));
        }
    }

    /// `getRawBrightness(pos, darken)`: la mayor de la luz de bloque y la del cielo oscurecida.
    fn raw_brightness(&mut self, position: BlockCoord, darken: i32) -> i32 {
        let (sky, block) = self.light(position);
        (i32::from(sky) - darken).max(i32::from(block))
    }

    /// `getMaxLocalRawBrightness`: la luz con la hora y el clima.
    fn max_local_raw_brightness(&mut self, position: BlockCoord) -> i32 {
        let darken = self.sky_darken();
        self.raw_brightness(position, darken)
    }

    fn is_empty(&self, position: BlockCoord) -> bool {
        super::heightmap::is_air(self.state(position))
    }
}

/// Oscurecimiento del cielo por la hora y el clima (`Level.updateSkyBrightness`).
///
/// En 26.3 la luz del cielo sale de la línea de tiempo `day`: 15 de día y 4 de noche,
/// con rampas entre los tics 11867–13670 y 22330–24133, y la lluvia y la tormenta la
/// mezclan hacia 4 (`WeatherAttributes`). `skyDarken = 15 - luz`.
pub fn sky_darken(time_of_day: i64, weather: i32) -> i32 {
    // Fotogramas de `timeline/day.json` (multiplicador de 15), en bucle de 24000.
    const FRAMES: [(f32, f32); 4] = [
        (133.0, 1.0),
        (11867.0, 1.0),
        (13670.0, 0.266_666_68),
        (22330.0, 0.266_666_68),
    ];
    let t = time_of_day.rem_euclid(24000) as f32;
    let mut multiplier = FRAMES[0].1;
    for index in 0..FRAMES.len() {
        let (start, from) = FRAMES[index];
        let (end, to) = if index + 1 < FRAMES.len() {
            FRAMES[index + 1]
        } else {
            (FRAMES[0].0 + 24000.0, FRAMES[0].1)
        };
        let shifted = if t < FRAMES[0].0 { t + 24000.0 } else { t };
        if (start..end).contains(&shifted) {
            let progress = (shifted - start) / (end - start);
            multiplier = from + (to - from) * progress;
            break;
        }
    }
    let mut level = 15.0 * multiplier;
    if weather >= super::weather::RAIN {
        level += (4.0 - level) * 0.3125;
    }
    if weather >= super::weather::THUNDER {
        level += (4.0 - level) * 0.527_343_75;
    }
    (15.0 - level) as i32
}

#[cfg(test)]
pub mod test_level {
    //! Mundo de prueba: un mapa de bloques sobre aire (o sobre piedra bajo `floor`).
    use std::collections::HashMap;

    use super::*;

    pub struct TestLevel {
        pub blocks: HashMap<BlockCoord, i32>,
        pub sim: BlockSimulation,
        /// Debajo de esta altura todo es piedra.
        pub floor: i32,
        pub sky: u8,
        pub block_light: u8,
        pub darken: i32,
        pub raining: bool,
        pub difficulty: i32,
        pub entities: HashMap<BlockCoord, (u32, u32)>,
        /// Lo que se escribió, en orden.
        pub writes: Vec<(BlockCoord, i32)>,
    }

    impl Default for TestLevel {
        fn default() -> Self {
            Self {
                blocks: HashMap::new(),
                sim: BlockSimulation::default(),
                floor: 0,
                sky: 15,
                block_light: 0,
                darken: 0,
                raining: false,
                difficulty: 2,
                entities: HashMap::new(),
                writes: Vec::new(),
            }
        }
    }

    impl TestLevel {
        pub fn put(&mut self, position: BlockCoord, state: i32) {
            self.blocks.insert(position, state);
        }

        pub fn named(&mut self, position: BlockCoord, name: &str) -> i32 {
            let state = block_state::default_state(name);
            assert!(state != 0 || name == "air", "bloque {name}");
            self.blocks.insert(position, state);
            state
        }
    }

    impl BlockLevel for TestLevel {
        fn state(&self, position: BlockCoord) -> i32 {
            match self.blocks.get(&position) {
                Some(&state) => state,
                None if position.y < self.floor => 1,
                None => BLOCK_STATE_AIR,
            }
        }

        fn set(&mut self, position: BlockCoord, state: i32) -> bool {
            if self.state(position) == state {
                return false;
            }
            self.blocks.insert(position, state);
            self.writes.push((position, state));
            self.sim.note_change(position);
            true
        }

        fn sim(&mut self) -> &mut BlockSimulation {
            &mut self.sim
        }

        fn sim_ref(&self) -> &BlockSimulation {
            &self.sim
        }

        fn light(&mut self, _position: BlockCoord) -> (u8, u8) {
            (self.sky, self.block_light)
        }

        fn sky_darken(&self) -> i32 {
            self.darken
        }

        fn is_raining(&self) -> bool {
            self.raining
        }

        fn raining_at(&self, _position: BlockCoord) -> bool {
            self.raining
        }

        fn difficulty(&self) -> i32 {
            self.difficulty
        }

        fn entities_on(&self, position: BlockCoord) -> (u32, u32) {
            self.entities.get(&position).copied().unwrap_or((0, 0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sky_darkens_at_night_and_in_the_rain() {
        assert_eq!(sky_darken(6000, 0), 0);
        assert_eq!(sky_darken(18000, 0), 11);
        assert_eq!(sky_darken(1000, super::super::weather::RAIN), 3);
        assert!(sky_darken(6000, super::super::weather::THUNDER) > 3);
        // Rampa del atardecer: entre el día y la noche.
        let dusk = sky_darken(12800, 0);
        assert!((1..11).contains(&dusk), "{dusk}");
        // Amanecer: el bucle vuelve a subir antes del tic 133.
        assert!(sky_darken(23500, 0) < 11);
    }
}
