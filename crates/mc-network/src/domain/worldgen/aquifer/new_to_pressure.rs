
impl<'a> ChunkAquifer<'a> {
    fn new(
        config: &'a AquiferSampler,
        noise: &'a mut dyn AquiferEval,
        chunk_x: i32,
        chunk_z: i32,
        min_y: i32,
        height: i32,
    ) -> Self {
        let mut chunk = Self {
            config,
            noise: RefCell::new(noise),
            locations: HashMap::new(),
            statuses: HashMap::new(),
            surfaces: HashMap::new(),
            skip_above: i32::MAX,
        };
        // El techo por encima del que no hay acuíferos locales: la superficie más alta
        // de la zona más un margen (`skipSamplingAboveY`).
        let (min_x, max_x) = (chunk_x * 16, chunk_x * 16 + 15);
        let (min_z, max_z) = (chunk_z * 16, chunk_z * 16 + 15);
        let min_grid_x = grid_xz(min_x - 5);
        let max_grid_x = grid_xz(max_x - 5) + 1;
        let min_grid_z = grid_xz(min_z - 5);
        let max_grid_z = grid_xz(max_z - 5) + 1;
        let mut max_surface = i32::MIN;
        let mut qx = (min_grid_x << 4) >> 2;
        while qx <= ((max_grid_x << 4) + 9) >> 2 {
            let mut qz = (min_grid_z << 4) >> 2;
            while qz <= ((max_grid_z << 4) + 9) >> 2 {
                max_surface = max_surface.max(chunk.surface_level(qx << 2, qz << 2));
                qz += 1;
            }
            qx += 1;
        }
        let adjusted = max_surface + 8;
        let skip_grid_y = grid_y(adjusted + 12) + 1;
        chunk.skip_above = skip_grid_y * 12 + 11 - 1;
        let _ = (min_y, height);
        chunk
    }

    /// Superficie preliminar en la celda de 4×4 del bloque.
    fn surface_level(&mut self, block_x: i32, block_z: i32) -> i32 {
        let (qx, qz) = ((block_x >> 2) << 2, (block_z >> 2) << 2);
        if let Some(&level) = self.surfaces.get(&(qx, qz)) {
            return level;
        }
        let level = self.eval(AquiferNoise::Surface, qx, 0, qz).floor() as i32;
        self.surfaces.insert((qx, qz), level);
        level
    }

    fn location(&mut self, grid: (i32, i32, i32)) -> (i32, i32, i32) {
        if let Some(&location) = self.locations.get(&grid) {
            return location;
        }
        let mut random = self.config.factory.at(grid.0, grid.1, grid.2);
        let x = (grid.0 << 4) + random.next_int_bounded(10);
        let y = grid.1 * 12 + random.next_int_bounded(9);
        let z = (grid.2 << 4) + random.next_int_bounded(10);
        self.locations.insert(grid, (x, y, z));
        (x, y, z)
    }

    fn status(&mut self, grid: (i32, i32, i32)) -> FluidStatus {
        if let Some(&status) = self.statuses.get(&grid) {
            return status;
        }
        let (x, y, z) = self.location(grid);
        let status = self.compute_fluid(x, y, z);
        self.statuses.insert(grid, status);
        status
    }

    fn eval(&self, noise: AquiferNoise, x: i32, y: i32, z: i32) -> f64 {
        self.noise.borrow_mut().eval(noise, x, y, z)
    }

    /// `computeFluid` del punto de una celda.
    fn compute_fluid(&mut self, x: i32, y: i32, z: i32) -> FluidStatus {
        let global = self.config.global(y);
        let mut lowest = i32::MAX;
        let top = y + 12;
        let bottom = y - 12;
        let mut center_under_fluid = false;
        for (ox, oz) in SURFACE_OFFSETS {
            let (sx, sz) = (x + (ox << 4), z + (oz << 4));
            let surface = self.surface_level(sx, sz);
            let adjusted = surface + 8;
            let start = ox == 0 && oz == 0;
            if start && bottom > adjusted {
                return global;
            }
            let pokes = top > adjusted;
            if pokes || start {
                let at_surface = self.config.global(adjusted);
                if at_surface.at(adjusted) != 0 {
                    if start {
                        center_under_fluid = true;
                    }
                    if pokes {
                        return at_surface;
                    }
                }
            }
            lowest = lowest.min(surface);
        }
        let level = self.surface_fluid_level(x, y, z, global, lowest, center_under_fluid);
        FluidStatus {
            level,
            fluid: self.fluid_type(x, y, z, global, level),
        }
    }

    fn surface_fluid_level(
        &self,
        x: i32,
        y: i32,
        z: i32,
        global: FluidStatus,
        lowest: i32,
        center_under: bool,
    ) -> i32 {
        let (partial, full) = if self.eval(AquiferNoise::Exclusion, x, y, z) > 0.0 {
            (-1.0, -1.0)
        } else {
            let below = lowest + 8 - y;
            let factor = if center_under {
                clamped_map(f64::from(below), 0.0, 64.0, 1.0, 0.0)
            } else {
                0.0
            };
            let noise = self
                .eval(AquiferNoise::Floodedness, x, y, z)
                .clamp(-1.0, 1.0);
            let full_threshold = map(factor, 1.0, 0.0, -0.3, 0.8);
            let partial_threshold = map(factor, 1.0, 0.0, -0.8, 0.4);
            (noise - partial_threshold, noise - full_threshold)
        };
        if full > 0.0 {
            global.level
        } else if partial > 0.0 {
            let cell = (x.div_euclid(16), y.div_euclid(40), z.div_euclid(16));
            let middle = cell.1 * 40 + 20;
            let spread = self.eval(AquiferNoise::Spread, cell.0, cell.1, cell.2) * 10.0;
            let quantized = (spread / 3.0).floor() as i32 * 3;
            lowest.min(middle + quantized)
        } else {
            WAY_BELOW_MIN_Y
        }
    }

    fn fluid_type(&self, x: i32, y: i32, z: i32, global: FluidStatus, level: i32) -> i32 {
        if level <= -10 && level != WAY_BELOW_MIN_Y && global.fluid != self.config.lava_state {
            let cell = (x.div_euclid(64), y.div_euclid(40), z.div_euclid(64));
            if self.eval(AquiferNoise::Lava, cell.0, cell.1, cell.2).abs() > 0.3 {
                return self.config.lava_state;
            }
        }
        global.fluid
    }

    /// `computeSubstance` para un bloque sin piedra: `Some(estado)` (aire, agua o lava)
    /// o `None` si toca piedra (una barrera entre dos acuíferos).
    fn substance(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        density: &dyn Fn(i32, i32, i32) -> f64,
    ) -> Option<i32> {
        let global = self.config.global(y);
        if y > self.skip_above {
            return Some(global.at(y));
        }
        if global.at(y) == self.config.lava_state {
            return Some(self.config.lava_state);
        }
        let anchor = (grid_xz(x - 5), grid_y(y + 1), grid_xz(z - 5));
        let mut closest = [(i32::MAX, (0, 0, 0)); 4];
        for gx in 0..=1 {
            for gy in -1..=1 {
                for gz in 0..=1 {
                    let grid = (anchor.0 + gx, anchor.1 + gy, anchor.2 + gz);
                    let location = self.location(grid);
                    let (dx, dy, dz) = (location.0 - x, location.1 - y, location.2 - z);
                    let distance = dx * dx + dy * dy + dz * dz;
                    // Inserción ordenada con `>=`, como el Java (los empates desplazan).
                    if let Some(slot) = closest.iter().position(|(known, _)| *known >= distance) {
                        closest.copy_within(slot..3, slot + 1);
                        closest[slot] = (distance, grid);
                    }
                }
            }
        }
        let status1 = self.status(closest[0].1);
        let similarity12 = similarity(closest[0].0, closest[1].0);
        let fluid = status1.at(y);
        if similarity12 <= 0.0 {
            return Some(fluid);
        }
        if fluid == self.config.fluid
            && self.config.global(y - 1).at(y - 1) == self.config.lava_state
        {
            return Some(fluid);
        }
        let block_density = density(x, y, z);
        let mut barrier = f64::NAN;
        let status2 = self.status(closest[1].1);
        if block_density + similarity12 * self.pressure(x, y, z, &mut barrier, status1, status2)
            > 0.0
        {
            return None;
        }
        let status3 = self.status(closest[2].1);
        let similarity13 = similarity(closest[0].0, closest[2].0);
        if similarity13 > 0.0
            && block_density
                + similarity12
                    * similarity13
                    * self.pressure(x, y, z, &mut barrier, status1, status3)
                > 0.0
        {
            return None;
        }
        let similarity23 = similarity(closest[1].0, closest[2].0);
        if similarity23 > 0.0
            && block_density
                + similarity12
                    * similarity23
                    * self.pressure(x, y, z, &mut barrier, status2, status3)
                > 0.0
        {
            return None;
        }
        Some(fluid)
    }

    /// `calculatePressure`: cuánto empuja la barrera entre dos acuíferos.
    fn pressure(
        &self,
        x: i32,
        y: i32,
        z: i32,
        barrier: &mut f64,
        first: FluidStatus,
        second: FluidStatus,
    ) -> f64 {
        let (a, b) = (first.at(y), second.at(y));
        let (water, lava) = (self.config.fluid, self.config.lava_state);
        if (a == lava && b == water) || (a == water && b == lava) {
            return 2.0;
        }
        let diff = (first.level - second.level).abs();
        if diff == 0 {
            return 0.0;
        }
        let average = 0.5 * (f64::from(first.level) + f64::from(second.level));
        let above = f64::from(y) + 0.5 - average;
        let towards_middle = f64::from(diff) / 2.0 - above.abs();
        let gradient = if above > 0.0 {
            if towards_middle > 0.0 {
                towards_middle / 1.5
            } else {
                towards_middle / 2.5
            }
        } else {
            let center = 3.0 + towards_middle;
            if center > 0.0 {
                center / 3.0
            } else {
                center / 10.0
            }
        };
        let noise = if (-2.0..=2.0).contains(&gradient) {
            if barrier.is_nan() {
                *barrier = self.eval(AquiferNoise::Barrier, x, y, z);
            }
            *barrier
        } else {
            0.0
        };
        2.0 * (noise + gradient)
    }
}
