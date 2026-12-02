//! Funciones de densidad de vanilla 26.3: el árbol que describen los JSON de
//! `worldgen/density_function` y `noise_settings`. Aquí solo se lee la forma del árbol;
//! la evaluación llega después. Port de los codecs de `densityfunction/*`.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Abs,
    Square,
    Cube,
    Sqrt,
    HalfNegative,
    QuarterNegative,
    Reciprocal,
    Negate,
    Squeeze,
    Log,
    Sign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundOp {
    Floor,
    Round,
    Ceil,
    Truncate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Simple {
    Beardifier,
    BlendAlpha,
    BlendOffset,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Spline {
    Constant(f32),
    Multipoint {
        coordinate: Box<Density>,
        points: Vec<SplinePoint>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SplinePoint {
    pub location: f32,
    pub value: Spline,
    pub derivative: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Density {
    /// Un número fijo en el JSON.
    Constant(f32),
    /// Un nombre del registro, p. ej. `minecraft:overworld/continents`.
    Reference(String),
    Unary {
        op: UnaryOp,
        input: Box<Density>,
    },
    Round {
        op: RoundOp,
        input: Box<Density>,
        multiple: Box<Density>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Density>,
        right: Box<Density>,
    },
    Clamp {
        input: Box<Density>,
        min: f32,
        max: f32,
    },
    Noise {
        noise: String,
        xz_scale: f64,
        y_scale: f64,
        shift_x: Box<Density>,
        shift_z: Box<Density>,
    },
    ShiftA(String),
    ShiftB(String),
    Gradient {
        axis: Axis,
        from_coordinate: i32,
        to_coordinate: i32,
        from_value: f32,
        to_value: f32,
    },
    Lerp {
        alpha: Box<Density>,
        first: Box<Density>,
        second: Box<Density>,
    },
    RangeChoice {
        input: Box<Density>,
        min_inclusive: f32,
        max_exclusive: f32,
        when_in_range: Box<Density>,
        when_out_of_range: Box<Density>,
    },
    IntervalSelect {
        input: Box<Density>,
        thresholds: Vec<f32>,
        functions: Vec<Density>,
    },
    Cache(Box<Density>),
    BlendDensity(Box<Density>),
    Interpolated {
        input: Box<Density>,
        cell_size_xz: i32,
        cell_size_y: i32,
    },
    Slice {
        axis: Axis,
        coordinate: i32,
        input: Box<Density>,
    },
    FindTopSurface {
        density: Box<Density>,
        upper_bound: Box<Density>,
        lower_bound: i32,
        cell_height: i32,
    },
    Spline(Spline),
    OldBlendedNoise {
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    },
    Simple(Simple),
    /// Funciones que solo existen en otras dimensiones (fin, `distance_to_point`).
    Other(String),
}

/// Lee una función de densidad de su forma en el JSON: número, nombre o objeto con `type`.
pub fn parse(value: &Value) -> Result<Density, String> {
    match value {
        Value::Number(number) => number
            .as_f64()
            .map(|n| Density::Constant(n as f32))
            .ok_or_else(|| format!("número no válido: {number}")),
        Value::String(name) => Ok(Density::Reference(name.clone())),
        Value::Object(object) => {
            let kind = object
                .get("type")
                .and_then(Value::as_str)
                .ok_or("objeto sin \"type\"")?;
            parse_typed(kind.trim_start_matches("minecraft:"), value)
        }
        other => Err(format!("forma de función no reconocida: {other}")),
    }
}

fn field<'a>(value: &'a Value, name: &str) -> Result<&'a Value, String> {
    value
        .get(name)
        .ok_or_else(|| format!("falta el campo \"{name}\""))
}

fn density_field(value: &Value, name: &str) -> Result<Box<Density>, String> {
    Ok(Box::new(parse(field(value, name)?)?))
}

fn float_field(value: &Value, name: &str) -> Result<f32, String> {
    field(value, name)?
        .as_f64()
        .map(|n| n as f32)
        .ok_or_else(|| format!("\"{name}\" no es un número"))
}

fn double_field(value: &Value, name: &str) -> Result<f64, String> {
    field(value, name)?
        .as_f64()
        .ok_or_else(|| format!("\"{name}\" no es un número"))
}

fn int_field(value: &Value, name: &str) -> Result<i32, String> {
    field(value, name)?
        .as_i64()
        .map(|n| n as i32)
        .ok_or_else(|| format!("\"{name}\" no es un entero"))
}

fn string_field(value: &Value, name: &str) -> Result<String, String> {
    field(value, name)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("\"{name}\" no es texto"))
}

fn axis_field(value: &Value, name: &str) -> Result<Axis, String> {
    match string_field(value, name)?.as_str() {
        "x" => Ok(Axis::X),
        "y" => Ok(Axis::Y),
        "z" => Ok(Axis::Z),
        other => Err(format!("eje desconocido: {other}")),
    }
}

/// Un campo opcional de función de densidad, con el valor por defecto de vanilla.
fn optional_density(value: &Value, name: &str, default: f32) -> Result<Box<Density>, String> {
    match value.get(name) {
        Some(inner) => Ok(Box::new(parse(inner)?)),
        None => Ok(Box::new(Density::Constant(default))),
    }
}

fn parse_typed(kind: &str, value: &Value) -> Result<Density, String> {
    let unary = |op| -> Result<Density, String> {
        Ok(Density::Unary {
            op,
            input: density_field(value, "input")?,
        })
    };
    let binary = |op| -> Result<Density, String> {
        Ok(Density::Binary {
            op,
            left: density_field(value, "left")?,
            right: density_field(value, "right")?,
        })
    };
    match kind {
        "abs" => unary(UnaryOp::Abs),
        "square" => unary(UnaryOp::Square),
        "cube" => unary(UnaryOp::Cube),
        "sqrt" => unary(UnaryOp::Sqrt),
        "half_negative" => unary(UnaryOp::HalfNegative),
        "quarter_negative" => unary(UnaryOp::QuarterNegative),
        "reciprocal" => unary(UnaryOp::Reciprocal),
        "negate" => unary(UnaryOp::Negate),
        "squeeze" => unary(UnaryOp::Squeeze),
        "log" => unary(UnaryOp::Log),
        "sign" => unary(UnaryOp::Sign),
        "floor" | "round" | "ceil" | "truncate" => {
            let op = match kind {
                "floor" => RoundOp::Floor,
                "round" => RoundOp::Round,
                "ceil" => RoundOp::Ceil,
                _ => RoundOp::Truncate,
            };
            Ok(Density::Round {
                op,
                input: density_field(value, "input")?,
                multiple: optional_density(value, "multiple", 1.0)?,
            })
        }
        "add" => binary(BinaryOp::Add),
        "sub" => binary(BinaryOp::Sub),
        "mul" => binary(BinaryOp::Mul),
        "div" => binary(BinaryOp::Div),
        "min" => binary(BinaryOp::Min),
        "max" => binary(BinaryOp::Max),
        "clamp" => Ok(Density::Clamp {
            input: density_field(value, "input")?,
            min: float_field(value, "min")?,
            max: float_field(value, "max")?,
        }),
        "noise" => Ok(Density::Noise {
            noise: string_field(value, "noise")?,
            xz_scale: double_field(value, "xz_scale")?,
            y_scale: double_field(value, "y_scale")?,
            shift_x: optional_density(value, "shift_x", 0.0)?,
            shift_z: optional_density(value, "shift_z", 0.0)?,
        }),
        "shift_a" => Ok(Density::ShiftA(string_field(value, "noise")?)),
        "shift_b" => Ok(Density::ShiftB(string_field(value, "noise")?)),
        "gradient" => Ok(Density::Gradient {
            axis: axis_field(value, "axis")?,
            from_coordinate: int_field(value, "from_coordinate")?,
            to_coordinate: int_field(value, "to_coordinate")?,
            from_value: float_field(value, "from_value")?,
            to_value: float_field(value, "to_value")?,
        }),
        "lerp" => Ok(Density::Lerp {
            alpha: density_field(value, "alpha")?,
            first: density_field(value, "first")?,
            second: density_field(value, "second")?,
        }),
        "range_choice" => Ok(Density::RangeChoice {
            input: density_field(value, "input")?,
            min_inclusive: float_field(value, "min_inclusive")?,
            max_exclusive: float_field(value, "max_exclusive")?,
            when_in_range: density_field(value, "when_in_range")?,
            when_out_of_range: density_field(value, "when_out_of_range")?,
        }),
        "interval_select" => {
            let thresholds = field(value, "thresholds")?
                .as_array()
                .ok_or("\"thresholds\" no es una lista")?
                .iter()
                .map(|t| t.as_f64().map(|n| n as f32).ok_or("umbral no numérico"))
                .collect::<Result<Vec<f32>, _>>()?;
            let functions = field(value, "functions")?
                .as_array()
                .ok_or("\"functions\" no es una lista")?
                .iter()
                .map(parse)
                .collect::<Result<Vec<Density>, _>>()?;
            Ok(Density::IntervalSelect {
                input: density_field(value, "input")?,
                thresholds,
                functions,
            })
        }
        "cache" => Ok(Density::Cache(density_field(value, "input")?)),
        "blend_density" => Ok(Density::BlendDensity(density_field(value, "input")?)),
        "interpolated" => Ok(Density::Interpolated {
            input: density_field(value, "input")?,
            cell_size_xz: int_field(value, "cell_size_xz")?,
            cell_size_y: int_field(value, "cell_size_y")?,
        }),
        "slice" => Ok(Density::Slice {
            axis: axis_field(value, "axis")?,
            coordinate: int_field(value, "coordinate")?,
            input: density_field(value, "input")?,
        }),
        "find_top_surface" => Ok(Density::FindTopSurface {
            density: density_field(value, "density")?,
            upper_bound: density_field(value, "upper_bound")?,
            lower_bound: int_field(value, "lower_bound")?,
            cell_height: int_field(value, "cell_height")?,
        }),
        "spline" => Ok(Density::Spline(parse_spline(field(value, "spline")?)?)),
        "old_blended_noise" => Ok(Density::OldBlendedNoise {
            xz_scale: double_field(value, "xz_scale")?,
            y_scale: double_field(value, "y_scale")?,
            xz_factor: double_field(value, "xz_factor")?,
            y_factor: double_field(value, "y_factor")?,
            smear_scale_multiplier: double_field(value, "smear_scale_multiplier")?,
        }),
        "beardifier" => Ok(Density::Simple(Simple::Beardifier)),
        "blend_alpha" => Ok(Density::Simple(Simple::BlendAlpha)),
        "blend_offset" => Ok(Density::Simple(Simple::BlendOffset)),
        "end_outer_islands" | "distance_to_point" => Ok(Density::Other(kind.to_owned())),
        other => Err(format!("tipo de función desconocido: {other}")),
    }
}

/// Un spline es un número fijo, o un multipunto con su coordenada y sus puntos.
pub fn parse_spline(value: &Value) -> Result<Spline, String> {
    if let Some(constant) = value.as_f64() {
        return Ok(Spline::Constant(constant as f32));
    }
    let coordinate = density_field(value, "coordinate")?;
    let points = field(value, "points")?
        .as_array()
        .ok_or("\"points\" no es una lista")?
        .iter()
        .map(|point| {
            Ok(SplinePoint {
                location: float_field(point, "location")?,
                value: parse_spline(field(point, "value")?)?,
                derivative: float_field(point, "derivative")?,
            })
        })
        .collect::<Result<Vec<SplinePoint>, String>>()?;
    Ok(Spline::Multipoint { coordinate, points })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// La carpeta `worldgen` del juego, o `None` si no hay datos configurados.
    fn worldgen_dir() -> Option<PathBuf> {
        crate::adapters::data_pack::game_data_dir().map(|root| root.join("worldgen"))
    }

    fn json_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                json_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "json") {
                out.push(path);
            }
        }
    }

    #[test]
    fn every_overworld_density_function_parses() {
        let Some(worldgen) = worldgen_dir() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let dir = worldgen.join("density_function");
        assert!(dir.is_dir(), "no encuentro {}", dir.display());
        let mut files = Vec::new();
        json_files(&dir, &mut files);
        assert!(files.len() >= 50, "pocos archivos: {}", files.len());
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let value: Value = serde_json::from_str(&text).unwrap();
            parse(&value).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        }
    }

    #[test]
    fn a_constant_and_a_reference_parse_in_their_short_forms() {
        assert_eq!(
            parse(&serde_json::json!(0.5)).unwrap(),
            Density::Constant(0.5)
        );
        assert_eq!(
            parse(&serde_json::json!("minecraft:overworld/continents")).unwrap(),
            Density::Reference("minecraft:overworld/continents".to_owned())
        );
    }

    #[test]
    fn an_unknown_type_is_an_error_not_a_silent_zero() {
        let value = serde_json::json!({"type": "minecraft:nope", "input": 1.0});
        assert!(parse(&value).is_err());
    }
}
