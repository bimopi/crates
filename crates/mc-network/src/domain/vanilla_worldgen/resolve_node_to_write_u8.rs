
/// Sustituye las referencias por el árbol apuntado, detectando ciclos.
fn resolve_node(
    node: &Density,
    parsed: &HashMap<String, Density>,
    stack: &mut Vec<String>,
) -> Result<Arc<Density>, String> {
    let mut boxed = |input: &Density| -> Result<Box<Density>, String> {
        resolve_node(input, parsed, stack).map(|tree| Box::new((*tree).clone()))
    };
    let tree = match node {
        Density::Reference(name) => {
            if stack.iter().any(|seen| seen == name) {
                return Err(format!("ciclo de referencias en {name}"));
            }
            stack.push(name.clone());
            let target = parsed
                .get(name)
                .ok_or_else(|| format!("referencia sin archivo: {name}"))?;
            let tree = resolve_node(target, parsed, stack)?;
            stack.pop();
            return Ok(tree);
        }
        Density::Unary { op, input } => Arc::new(Density::Unary {
            op: *op,
            input: boxed(input)?,
        }),
        Density::Round {
            op,
            input,
            multiple,
        } => Arc::new(Density::Round {
            op: *op,
            input: boxed(input)?,
            multiple: boxed(multiple)?,
        }),
        Density::Binary { op, left, right } => Arc::new(Density::Binary {
            op: *op,
            left: boxed(left)?,
            right: boxed(right)?,
        }),
        Density::Clamp { input, min, max } => Arc::new(Density::Clamp {
            input: boxed(input)?,
            min: *min,
            max: *max,
        }),
        Density::Noise {
            noise,
            xz_scale,
            y_scale,
            shift_x,
            shift_z,
        } => Arc::new(Density::Noise {
            noise: noise.clone(),
            xz_scale: *xz_scale,
            y_scale: *y_scale,
            shift_x: boxed(shift_x)?,
            shift_z: boxed(shift_z)?,
        }),
        Density::Lerp {
            alpha,
            first,
            second,
        } => Arc::new(Density::Lerp {
            alpha: boxed(alpha)?,
            first: boxed(first)?,
            second: boxed(second)?,
        }),
        Density::RangeChoice {
            input,
            min_inclusive,
            max_exclusive,
            when_in_range,
            when_out_of_range,
        } => Arc::new(Density::RangeChoice {
            input: boxed(input)?,
            min_inclusive: *min_inclusive,
            max_exclusive: *max_exclusive,
            when_in_range: boxed(when_in_range)?,
            when_out_of_range: boxed(when_out_of_range)?,
        }),
        Density::IntervalSelect {
            input,
            thresholds,
            functions,
        } => Arc::new(Density::IntervalSelect {
            input: boxed(input)?,
            thresholds: thresholds.clone(),
            functions: functions
                .iter()
                .map(&mut boxed)
                .collect::<Result<Vec<Box<Density>>, String>>()?
                .into_iter()
                .map(|boxed_tree| *boxed_tree)
                .collect(),
        }),
        Density::Cache(input) => Arc::new(Density::Cache(boxed(input)?)),
        Density::BlendDensity(input) => Arc::new(Density::BlendDensity(boxed(input)?)),
        Density::Interpolated {
            input,
            cell_size_xz,
            cell_size_y,
        } => Arc::new(Density::Interpolated {
            input: boxed(input)?,
            cell_size_xz: *cell_size_xz,
            cell_size_y: *cell_size_y,
        }),
        Density::Slice {
            axis,
            coordinate,
            input,
        } => Arc::new(Density::Slice {
            axis: *axis,
            coordinate: *coordinate,
            input: boxed(input)?,
        }),
        Density::FindTopSurface {
            density,
            upper_bound,
            lower_bound,
            cell_height,
        } => Arc::new(Density::FindTopSurface {
            density: boxed(density)?,
            upper_bound: boxed(upper_bound)?,
            lower_bound: *lower_bound,
            cell_height: *cell_height,
        }),
        Density::Spline(spline) => {
            Arc::new(Density::Spline(resolve_spline(spline, parsed, stack)?))
        }
        leaf @ (Density::Constant(_)
        | Density::ShiftA(_)
        | Density::ShiftB(_)
        | Density::Gradient { .. }
        | Density::OldBlendedNoise { .. }
        | Density::Simple(_)
        | Density::Other(_)) => Arc::new(leaf.clone()),
    };
    Ok(tree)
}

fn resolve_spline(
    spline: &Spline,
    parsed: &HashMap<String, Density>,
    stack: &mut Vec<String>,
) -> Result<Spline, String> {
    match spline {
        Spline::Constant(value) => Ok(Spline::Constant(*value)),
        Spline::Multipoint { coordinate, points } => Ok(Spline::Multipoint {
            coordinate: resolve_node(coordinate, parsed, stack)
                .map(|tree| Box::new((*tree).clone()))?,
            points: points
                .iter()
                .map(|point| -> Result<SplinePoint, String> {
                    Ok(SplinePoint {
                        location: point.location,
                        value: resolve_spline(&point.value, parsed, stack)?,
                        derivative: point.derivative,
                    })
                })
                .collect::<Result<Vec<SplinePoint>, String>>()?,
        }),
    }
}

/// Carga los parámetros de los ruidos nombrados (`worldgen/noise/*.json`).
fn load_noise_parameters(dir: &Path) -> Result<HashMap<String, NoiseParameters>, String> {
    let mut files = HashMap::new();
    json_files(dir, "", &mut files);
    let mut parameters = HashMap::new();
    for (name, path) in &files {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        let mut noise = NoiseParameters::new(
            value
                .get("base_octave")
                .and_then(serde_json::Value::as_i64)
                .ok_or_else(|| format!("{} sin base_octave", path.display()))? as i32,
            value
                .get("octave_count")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(1) as i32,
        );
        if let Some(amplitude) = value
            .get("base_amplitude")
            .and_then(serde_json::Value::as_f64)
        {
            noise.base_amplitude = amplitude;
        }
        match value.get("normalize") {
            Some(serde_json::Value::Bool(true)) | None => noise.normalize = Normalization::Enabled,
            Some(serde_json::Value::Bool(false)) => noise.normalize = Normalization::Disabled,
            Some(serde_json::Value::String(word)) if word == "legacy" => {
                noise.normalize = Normalization::Legacy
            }
            Some(other) => return Err(format!("normalize no válido: {other}")),
        }
        if let Some(modifiers) = value
            .get("amplitude_modifiers")
            .and_then(serde_json::Value::as_array)
        {
            noise.amplitude_modifiers = modifiers
                .iter()
                .map(|entry| entry.as_f64().unwrap_or(1.0))
                .collect();
        }
        parameters.insert(format!("minecraft:{name}"), noise);
    }
    Ok(parameters)
}

/// Hasher rápido para claves de enteros. El de la librería estándar es SipHash, pensado
/// contra ataques, y aquí la clave es un puntero y tres coordenadas.
#[derive(Clone, Copy, Default)]
struct FxBuild;

impl BuildHasher for FxBuild {
    type Hasher = FxHasher;

    fn build_hasher(&self) -> FxHasher {
        FxHasher(0)
    }
}

struct FxHasher(u64);

impl Hasher for FxHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut offset = 0;
        while offset + 8 <= bytes.len() {
            let mut chunk = [0u8; 8];
            chunk.copy_from_slice(&bytes[offset..offset + 8]);
            self.write_u64(u64::from_le_bytes(chunk));
            offset += 8;
        }
        for &byte in &bytes[offset..] {
            self.write_u8(byte);
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = self
            .0
            .wrapping_add(value)
            .rotate_left(5)
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_u8(&mut self, value: u8) {
        self.write_u64(u64::from(value));
    }
}
