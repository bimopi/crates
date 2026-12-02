
impl VanillaWorldgen {
    /// Carga los registros de `worldgen` del data pack y fija la semilla del mundo.
    pub fn load(data_root: &Path, seed: i64) -> Result<Self, String> {
        let parsed = load_density_functions(&data_root.join("worldgen/density_function"))?;
        let mut functions: HashMap<String, Arc<Density>> = HashMap::new();
        for (name, node) in &parsed {
            let resolved = resolve_node(node, &parsed, &mut Vec::new())?;
            functions.insert(name.clone(), resolved);
        }
        let noise_params = load_noise_parameters(&data_root.join("worldgen/noise"))?;
        let state = XoroshiroRandomSource::new(seed).fork_positional();
        Ok(Self {
            shared: Arc::new(SharedWorldgen {
                functions,
                parsed,
                noise_params,
                data_root: data_root.to_path_buf(),
            }),
            state,
            noises: RefCell::new(Vec::new()),
            blended: RefCell::new(Vec::new()),
            cache: RefCell::new(FxMap::with_capacity_and_hasher(4096, FxBuild)),
            interpolated: RefCell::new(FxMap::with_capacity_and_hasher(4096, FxBuild)),
            hot_cache: RefCell::new(None),
            hot_interp: RefCell::new(None),
        })
    }

    /// Otro generador con los mismos árboles y la misma semilla, y las cachés vacías.
    /// Crear ocho desde cero releía el data pack entero en cada entrada.
    pub fn blank_copy(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            state: self.state,
            noises: RefCell::new(Vec::new()),
            blended: RefCell::new(Vec::new()),
            cache: RefCell::new(FxMap::with_capacity_and_hasher(4096, FxBuild)),
            interpolated: RefCell::new(FxMap::with_capacity_and_hasher(4096, FxBuild)),
            hot_cache: RefCell::new(None),
            hot_interp: RefCell::new(None),
        }
    }

    fn data_root(&self) -> &Path {
        &self.shared.data_root
    }

    /// Resuelve un árbol definido dentro de un ajuste (no del registro de funciones).
    pub fn resolve_inline(&self, value: &serde_json::Value) -> Result<Arc<Density>, String> {
        let node = parse(value)?;
        resolve_node(&node, &self.shared.parsed, &mut Vec::new())
    }

    /// El árbol resuelto de una función del registro, o error si no existe.
    pub fn resolved(&self, name: &str) -> Result<Arc<Density>, String> {
        self.shared
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no existe la función de densidad: {name}"))
    }

    /// Ruido normalizado de un nombre, creado una sola vez y compartido.
    pub fn noise(&self, name: &str) -> Arc<NormalNoise> {
        self.noise_for(name)
    }

    /// La fuente posicional del mundo, para derivar fuentes nuevas (bandas, vetas).
    pub fn positional_state(&self) -> XoroshiroPositionalFactory {
        self.state
    }

    /// Vacía la memoización por coordenada. Los ruidos ya creados se conservan.
    /// Se llama entre chunks: sin esto el mapa de celdas crece con el mundo y cada
    /// bloque siguiente busca en un mapa cada vez más grande.
    pub fn clear_caches(&self) {
        self.cache.borrow_mut().clear();
        self.interpolated.borrow_mut().clear();
        *self.hot_cache.borrow_mut() = None;
        *self.hot_interp.borrow_mut() = None;
    }

    fn noise_for(&self, name: &str) -> Arc<NormalNoise> {
        if let Some((_, noise)) = self
            .noises
            .borrow()
            .iter()
            .find(|(stored, _)| stored == name)
        {
            return Arc::clone(noise);
        }
        let parameters = self
            .shared
            .noise_params
            .get(name)
            .cloned()
            .unwrap_or_else(|| NoiseParameters::new(0, 1));
        let mut source = self.state.from_hash_of(name);
        let noise = Arc::new(NormalNoise::new(&parameters, &mut source));
        self.noises
            .borrow_mut()
            .push((name.to_owned(), Arc::clone(&noise)));
        noise
    }

    /// El terreno antiguo (`old_blended_noise`) para unos parámetros, creado una sola vez.
    fn blended_for(
        &self,
        id: usize,
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    ) -> BlendedFbm {
        if let Some((_, existing)) = self
            .blended
            .borrow()
            .iter()
            .find(|(stored, _)| *stored == id)
        {
            return existing.clone();
        }
        let mut source = self.state.from_hash_of(TERRAIN_SEED_NAME);
        let fbm = BlendedFbm::new(
            xz_scale,
            y_scale,
            xz_factor,
            y_factor,
            smear_scale_multiplier,
            &mut source,
        );
        self.blended.borrow_mut().push((id, fbm.clone()));
        fbm
    }

    /// Un terreno antiguo nuevo para unos parámetros, sin pasar por la caché. Es el
    /// mismo que crea `blended_for`: la fuente sale siempre de `minecraft:terrain`.
    pub(crate) fn build_blended(
        &self,
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    ) -> BlendedFbm {
        let mut source = self.state.from_hash_of(TERRAIN_SEED_NAME);
        BlendedFbm::new(
            xz_scale,
            y_scale,
            xz_factor,
            y_factor,
            smear_scale_multiplier,
            &mut source,
        )
    }

    /// Evalúa la función en un bloque, en `f32`, con el orden de operaciones de Java.
    pub fn eval(&self, node: &Density, x: i32, y: i32, z: i32) -> f32 {
        if let Density::Cache(inner) = node {
            let key = (node as *const Density as usize, x, y, z);
            if let Some((hot_key, hot_value)) = *self.hot_cache.borrow() {
                if hot_key == key {
                    return hot_value;
                }
            }
            if let Some(value) = self.cache.borrow().get(&key).copied() {
                *self.hot_cache.borrow_mut() = Some((key, value));
                return value;
            }
            let value = self.eval(inner, x, y, z);
            self.cache.borrow_mut().insert(key, value);
            *self.hot_cache.borrow_mut() = Some((key, value));
            return value;
        }
        match node {
            Density::Constant(value) => *value,
            Density::Reference(name) => match self.shared.functions.get(name) {
                Some(resolved) => self.eval(resolved, x, y, z),
                None => panic!("referencia sin resolver: {name}"),
            },
            Density::Unary { op, input } => {
                let value = self.eval(input, x, y, z);
                match op {
                    UnaryOp::Abs => value.abs(),
                    UnaryOp::Square => value * value,
                    UnaryOp::Cube => value * value * value,
                    UnaryOp::Sqrt => (value as f64).sqrt() as f32,
                    UnaryOp::HalfNegative => leaky_relu(value, 0.5),
                    UnaryOp::QuarterNegative => leaky_relu(value, 0.25),
                    UnaryOp::Reciprocal => 1.0 / value,
                    UnaryOp::Negate => -value,
                    UnaryOp::Squeeze => {
                        let clamped = value.clamp(-1.0, 1.0);
                        clamped / 2.0 - clamped * clamped * clamped / 24.0
                    }
                    UnaryOp::Log => (value as f64).ln() as f32,
                    UnaryOp::Sign => value.signum(),
                }
            }
            Density::Round {
                op,
                input,
                multiple,
            } => {
                let value = self.eval(input, x, y, z);
                let multiple = self.eval(multiple, x, y, z);
                if multiple == 0.0 {
                    value
                } else {
                    let quotient = value / multiple;
                    let rounded = match op {
                        RoundOp::Floor => quotient.floor(),
                        RoundOp::Round => (quotient + 0.5).floor(),
                        RoundOp::Ceil => quotient.ceil(),
                        RoundOp::Truncate => {
                            if quotient > 0.0 {
                                quotient.floor()
                            } else {
                                quotient.ceil()
                            }
                        }
                    };
                    rounded * multiple
                }
            }
            Density::Binary { op, left, right } => {
                let left = self.eval(left, x, y, z);
                let right = self.eval(right, x, y, z);
                match op {
                    BinaryOp::Add => left + right,
                    BinaryOp::Sub => left - right,
                    BinaryOp::Mul => left * right,
                    BinaryOp::Div => left / right,
                    BinaryOp::Min => left.min(right),
                    BinaryOp::Max => left.max(right),
                }
            }
            Density::Clamp { input, min, max } => self.eval(input, x, y, z).clamp(*min, *max),
            Density::Noise {
                noise,
                xz_scale,
                y_scale,
                shift_x,
                shift_z,
            } => {
                let noise = self.noise_for(noise);
                let shift_x = f64::from(self.eval(shift_x, x, y, z));
                let shift_z = f64::from(self.eval(shift_z, x, y, z));
                noise.get(
                    f64::from(x) * xz_scale + shift_x,
                    f64::from(y) * y_scale,
                    f64::from(z) * xz_scale + shift_z,
                )
            }
            Density::ShiftA(noise) => {
                let noise = self.noise_for(noise);
                noise.get(f64::from(x) * 0.25, 0.0, f64::from(z) * 0.25) * 4.0
            }
            Density::ShiftB(noise) => {
                let noise = self.noise_for(noise);
                noise.get(f64::from(z) * 0.25, f64::from(x) * 0.25, 0.0) * 4.0
            }
            Density::Gradient {
                axis,
                from_coordinate,
                to_coordinate,
                from_value,
                to_value,
            } => {
                let coordinate = match axis {
                    Axis::X => x,
                    Axis::Y => y,
                    Axis::Z => z,
                };
                let min = (*from_coordinate).min(*to_coordinate);
                let max = (*from_coordinate).max(*to_coordinate);
                let relative = coordinate.clamp(min, max) - from_coordinate;
                let factor = (to_value - from_value) / (to_coordinate - from_coordinate) as f32;
                from_value + relative as f32 * factor
            }
            Density::Lerp {
                alpha,
                first,
                second,
            } => {
                let alpha = self.eval(alpha, x, y, z);
                // Como el lerp compilado de vanilla: alfa 0 o 1 devuelven la rama directa.
                if alpha == 0.0 {
                    self.eval(first, x, y, z)
                } else if alpha == 1.0 {
                    self.eval(second, x, y, z)
                } else {
                    let first = self.eval(first, x, y, z);
                    let second = self.eval(second, x, y, z);
                    first + alpha * (second - first)
                }
            }
            Density::RangeChoice {
                input,
                min_inclusive,
                max_exclusive,
                when_in_range,
                when_out_of_range,
            } => {
                let value = self.eval(input, x, y, z);
                if value >= *min_inclusive && value < *max_exclusive {
                    self.eval(when_in_range, x, y, z)
                } else {
                    self.eval(when_out_of_range, x, y, z)
                }
            }
            Density::IntervalSelect {
                input,
                thresholds,
                functions,
            } => {
                let value = self.eval(input, x, y, z);
                let mut index = functions.len() - 1;
                for (position, threshold) in thresholds.iter().enumerate() {
                    if value < *threshold {
                        index = position;
                        break;
                    }
                }
                self.eval(&functions[index], x, y, z)
            }
            Density::Interpolated {
                input,
                cell_size_xz,
                cell_size_y,
            } => self.eval_interpolated(input, *cell_size_xz, *cell_size_y, x, y, z),
            Density::Slice {
                axis,
                coordinate,
                input,
            } => match axis {
                Axis::X => self.eval(input, *coordinate, y, z),
                Axis::Y => self.eval(input, x, *coordinate, z),
                Axis::Z => self.eval(input, x, y, *coordinate),
            },
            Density::FindTopSurface {
                density,
                upper_bound,
                lower_bound,
                cell_height,
            } => {
                let upper = self.eval(upper_bound, x, 0, z);
                let top_y =
                    (f64::from(upper) / f64::from(*cell_height)).floor() as i32 * cell_height;
                if top_y <= *lower_bound {
                    return *lower_bound as f32;
                }
                let mut probe_y = top_y;
                while probe_y >= *lower_bound {
                    if self.eval(density, x, probe_y, z) > 0.0 {
                        return probe_y as f32;
                    }
                    probe_y -= cell_height;
                }
                *lower_bound as f32
            }
            Density::Spline(spline) => self.eval_spline(spline, x, y, z),
            Density::OldBlendedNoise {
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear_scale_multiplier,
            } => {
                let id = node as *const Density as usize;
                let fbm = self.blended_for(
                    id,
                    *xz_scale,
                    *y_scale,
                    *xz_factor,
                    *y_factor,
                    *smear_scale_multiplier,
                );
                fbm.sample(x, y, z)
            }
            Density::Simple(simple) => match simple {
                Simple::Beardifier => 0.0,
                // El blender vacío: alfa 1 (se toma la rama segunda del lerp) y offset 0.
                Simple::BlendAlpha => 1.0,
                Simple::BlendOffset => 0.0,
            },
            Density::BlendDensity(input) => self.eval(input, x, y, z),
            Density::Cache(_) => unreachable!("la caché se evalúa antes del match"),
            // Las del End (`end_outer_islands`, `distance_to_point`) viven aparte.
            Density::Other(kind) => super::dimensions::end_islands::eval_other(kind, x, y, z),
        }
    }
}

/// Extrapolación lineal fuera del rango de un spline (`CubicSpline.linearExtend`).
fn linear_extend(input: f32, value: f32, derivative: f32, location: f32) -> f32 {
    if derivative == 0.0 {
        value
    } else {
        value + derivative * (input - location)
    }
}

fn json_files(dir: &Path, prefix: &str, out: &mut HashMap<String, PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = if prefix.is_empty() {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("")
                .to_owned()
        } else {
            format!(
                "{prefix}/{}",
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("")
            )
        };
        if path.is_dir() {
            json_files(&path, &name, out);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            out.insert(name, path);
        }
    }
}

/// Carga las funciones de densidad del data pack, sin resolver referencias.
fn load_density_functions(dir: &Path) -> Result<HashMap<String, Density>, String> {
    let mut files = HashMap::new();
    json_files(dir, "", &mut files);
    let mut parsed: HashMap<String, Density> = HashMap::new();
    for (name, path) in &files {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        parsed.insert(format!("minecraft:{name}"), parse(&value)?);
    }
    Ok(parsed)
}
