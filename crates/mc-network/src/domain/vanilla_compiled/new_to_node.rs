
impl<'a> DensityCompiler<'a> {
    /// Un compilador para un mundo con el marco vertical `min_y..min_y + height`.
    pub fn new(worldgen: &'a VanillaWorldgen, min_y: i32, height: i32) -> Self {
        Self {
            worldgen,
            ops: Vec::new(),
            uses_y: Vec::new(),
            dedup: HashMap::new(),
            noise_names: Vec::new(),
            noises: Vec::new(),
            blended_keys: Vec::new(),
            blended: Vec::new(),
            slots: Vec::new(),
            min_y,
            height,
            end_islands: None,
        }
    }

    /// Prepara `end_outer_islands` con la semilla del mundo. Sin esto, un árbol del
    /// End no se puede compilar. El Nether no la necesita.
    pub fn enable_end_islands(&mut self, seed: i64) {
        self.end_islands = Some(EndIslands::new(seed));
    }

    /// Añade un árbol y devuelve su nodo raíz. Dos árboles iguales dan el mismo nodo.
    pub fn add(&mut self, density: &Density) -> Result<NodeId, String> {
        self.node(density)
    }

    /// Termina el programa.
    pub fn finish(self) -> DensityProgram {
        let memo = self
            .ops
            .iter()
            .map(|op| !matches!(op, Op::Constant(_) | Op::Gradient { .. }))
            .collect();
        DensityProgram {
            ops: self.ops,
            uses_y: self.uses_y,
            memo,
            noises: self.noises,
            blended: self.blended,
            slots: self.slots,
            min_y: self.min_y,
            end_islands: self.end_islands,
        }
    }

    fn noise_index(&mut self, name: &str) -> u32 {
        if let Some(index) = self.noise_names.iter().position(|stored| stored == name) {
            return index as u32;
        }
        self.noise_names.push(name.to_owned());
        self.noises.push(self.worldgen.noise(name));
        (self.noises.len() - 1) as u32
    }

    /// Inserta un nodo, o devuelve el que ya era igual.
    fn intern(&mut self, op: Op, uses_y: bool) -> NodeId {
        let mut key = String::new();
        let _ = write!(key, "{op:?}");
        if let Some(&id) = self.dedup.get(&key) {
            return id;
        }
        let id = self.ops.len() as NodeId;
        self.ops.push(op);
        self.uses_y.push(uses_y);
        self.dedup.insert(key, id);
        id
    }

    fn y(&self, id: NodeId) -> bool {
        self.uses_y[id as usize]
    }

    fn spline(&mut self, spline: &Spline) -> Result<(CSpline, bool), String> {
        Ok(match spline {
            Spline::Constant(value) => (CSpline::Constant(*value), false),
            Spline::Multipoint { coordinate, points } => {
                let coordinate = self.node(coordinate)?;
                let mut uses_y = self.y(coordinate);
                let mut values = Vec::with_capacity(points.len());
                for point in points {
                    let (value, value_y) = self.spline(&point.value)?;
                    uses_y |= value_y;
                    values.push(value);
                }
                (
                    CSpline::Multipoint {
                        coordinate,
                        locations: points.iter().map(|point| point.location).collect(),
                        values: values.into_boxed_slice(),
                        derivatives: points.iter().map(|point| point.derivative).collect(),
                    },
                    uses_y,
                )
            }
        })
    }

    fn node(&mut self, density: &Density) -> Result<NodeId, String> {
        Ok(match density {
            Density::Constant(value) => self.intern(Op::Constant(*value), false),
            Density::Reference(name) => {
                let resolved = self.worldgen.resolved(name)?;
                self.node(&resolved)?
            }
            // La memoria es automática: cada nodo se calcula una vez por punto.
            Density::Cache(input) | Density::BlendDensity(input) => self.node(input)?,
            Density::Unary { op, input } => {
                let input = self.node(input)?;
                let uses_y = self.y(input);
                self.intern(Op::Unary(*op, input), uses_y)
            }
            Density::Round {
                op,
                input,
                multiple,
            } => {
                let input = self.node(input)?;
                let multiple = self.node(multiple)?;
                let uses_y = self.y(input) || self.y(multiple);
                self.intern(
                    Op::Round {
                        op: *op,
                        input,
                        multiple,
                    },
                    uses_y,
                )
            }
            Density::Binary { op, left, right } => {
                let left = self.node(left)?;
                let right = self.node(right)?;
                let uses_y = self.y(left) || self.y(right);
                self.intern(Op::Binary(*op, left, right), uses_y)
            }
            Density::Clamp { input, min, max } => {
                let input = self.node(input)?;
                let uses_y = self.y(input);
                self.intern(Op::Clamp(input, *min, *max), uses_y)
            }
            Density::Noise {
                noise,
                xz_scale,
                y_scale,
                shift_x,
                shift_z,
            } => {
                let shift_x = self.node(shift_x)?;
                let shift_z = self.node(shift_z)?;
                let noise = self.noise_index(noise);
                // Con `y_scale` 0 la coordenada `y` del ruido es siempre ±0, que da lo mismo.
                let uses_y = *y_scale != 0.0 || self.y(shift_x) || self.y(shift_z);
                self.intern(
                    Op::Noise {
                        noise,
                        xz_scale: *xz_scale,
                        y_scale: *y_scale,
                        shift_x,
                        shift_z,
                    },
                    uses_y,
                )
            }
            Density::ShiftA(noise) => {
                let noise = self.noise_index(noise);
                self.intern(Op::ShiftA(noise), false)
            }
            Density::ShiftB(noise) => {
                let noise = self.noise_index(noise);
                self.intern(Op::ShiftB(noise), false)
            }
            Density::Gradient {
                axis,
                from_coordinate,
                to_coordinate,
                from_value,
                to_value,
            } => self.intern(
                Op::Gradient {
                    axis: *axis,
                    from_coordinate: *from_coordinate,
                    to_coordinate: *to_coordinate,
                    from_value: *from_value,
                    to_value: *to_value,
                },
                *axis == Axis::Y,
            ),
            Density::Lerp {
                alpha,
                first,
                second,
            } => {
                let alpha = self.node(alpha)?;
                let first = self.node(first)?;
                let second = self.node(second)?;
                let uses_y = self.y(alpha) || self.y(first) || self.y(second);
                self.intern(Op::Lerp(alpha, first, second), uses_y)
            }
            Density::RangeChoice {
                input,
                min_inclusive,
                max_exclusive,
                when_in_range,
                when_out_of_range,
            } => {
                let input = self.node(input)?;
                let when_in_range = self.node(when_in_range)?;
                let when_out_of_range = self.node(when_out_of_range)?;
                let uses_y = self.y(input) || self.y(when_in_range) || self.y(when_out_of_range);
                self.intern(
                    Op::RangeChoice {
                        input,
                        min_inclusive: *min_inclusive,
                        max_exclusive: *max_exclusive,
                        when_in_range,
                        when_out_of_range,
                    },
                    uses_y,
                )
            }
            Density::IntervalSelect {
                input,
                thresholds,
                functions,
            } => {
                let input = self.node(input)?;
                let mut uses_y = self.y(input);
                let mut ids = Vec::with_capacity(functions.len());
                for function in functions {
                    let id = self.node(function)?;
                    uses_y |= self.y(id);
                    ids.push(id);
                }
                self.intern(
                    Op::IntervalSelect {
                        input,
                        thresholds: thresholds.clone().into_boxed_slice(),
                        functions: ids.into_boxed_slice(),
                    },
                    uses_y,
                )
            }
            Density::Interpolated {
                input,
                cell_size_xz,
                cell_size_y,
            } => {
                let input = self.node(input)?;
                let (cell_xz, cell_y) = (*cell_size_xz, *cell_size_y);
                // La rejilla se busca antes de crear el nodo: el mismo `input` y tamaño
                // comparten rejilla (y nodo).
                let probe = Op::Interpolated {
                    input,
                    cell_size_xz: cell_xz,
                    cell_size_y: cell_y,
                    slot: u32::MAX,
                };
                let mut probe_key = String::new();
                let _ = write!(probe_key, "{probe:?}");
                if let Some(&id) = self.dedup.get(&probe_key) {
                    return Ok(id);
                }
                let fits = cell_xz > 0
                    && cell_y > 0
                    && 16 % cell_xz == 0
                    && self.min_y.rem_euclid(cell_y) == 0
                    && self.height % cell_y == 0;
                let slot = self.slots.len() as u32;
                self.slots.push(SlotShape {
                    cell_xz,
                    cell_y,
                    count_xz: if fits { 16 / cell_xz + 1 } else { 0 },
                    count_y: if fits { self.height / cell_y + 1 } else { 0 },
                    shifts: (fits
                        && (cell_xz as u32).is_power_of_two()
                        && (cell_y as u32).is_power_of_two())
                    .then(|| (cell_xz.trailing_zeros(), cell_y.trailing_zeros())),
                });
                let id = self.ops.len() as NodeId;
                self.ops.push(Op::Interpolated {
                    input,
                    cell_size_xz: cell_xz,
                    cell_size_y: cell_y,
                    slot,
                });
                self.uses_y.push(true);
                self.dedup.insert(probe_key, id);
                id
            }
            Density::Slice {
                axis,
                coordinate,
                input,
            } => {
                let input = self.node(input)?;
                let uses_y = *axis != Axis::Y && self.y(input);
                self.intern(
                    Op::Slice {
                        axis: *axis,
                        coordinate: *coordinate,
                        input,
                    },
                    uses_y,
                )
            }
            Density::FindTopSurface {
                density,
                upper_bound,
                lower_bound,
                cell_height,
            } => {
                let density = self.node(density)?;
                let upper_bound = self.node(upper_bound)?;
                self.intern(
                    Op::FindTopSurface {
                        density,
                        upper_bound,
                        lower_bound: *lower_bound,
                        cell_height: *cell_height,
                    },
                    false,
                )
            }
            Density::Spline(spline) => {
                let (spline, uses_y) = self.spline(spline)?;
                self.intern(Op::Spline(Box::new(spline)), uses_y)
            }
            Density::OldBlendedNoise {
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear_scale_multiplier,
            } => {
                let mut key = String::new();
                let _ = write!(key, "{xz_scale:?} {y_scale:?} {xz_factor:?} {y_factor:?} {smear_scale_multiplier:?}");
                let index = match self.blended_keys.iter().position(|stored| *stored == key) {
                    Some(index) => index,
                    None => {
                        self.blended_keys.push(key);
                        self.blended.push(self.worldgen.build_blended(
                            *xz_scale,
                            *y_scale,
                            *xz_factor,
                            *y_factor,
                            *smear_scale_multiplier,
                        ));
                        self.blended.len() - 1
                    }
                };
                self.intern(Op::OldBlendedNoise(index as u32), true)
            }
            Density::Simple(simple) => {
                let value = match simple {
                    Simple::Beardifier => 0.0,
                    // El blender vacío: alfa 1 y offset 0, como en `VanillaWorldgen::eval`.
                    Simple::BlendAlpha => 1.0,
                    Simple::BlendOffset => 0.0,
                };
                self.intern(Op::Constant(value), false)
            }
            Density::Other(kind) => match kind.as_str() {
                "end_outer_islands" => {
                    if self.end_islands.is_none() {
                        return Err("end_outer_islands sin semilla".to_owned());
                    }
                    // No depende de y: una muestra sirve para toda la columna.
                    self.intern(Op::EndIslands, false)
                }
                "distance_to_point" => self.intern(Op::DistanceToPoint, true),
                other => return Err(format!("función de densidad no soportada: {other}")),
            },
        })
    }
}
