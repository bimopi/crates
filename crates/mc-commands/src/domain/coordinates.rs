//! Coordenadas de comando: absolutas, relativas (`~`) y locales (`^`).
//! Port de `WorldCoordinate`, `WorldCoordinates` y `LocalCoordinates`.

use super::error::CommandError;
use super::reader::StringReader;
use super::text::Text;

/// Una coordenada de mundo: valor y si es relativa a la fuente.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldCoordinate {
    pub relative: bool,
    pub value: f64,
}

impl WorldCoordinate {
    pub fn get(&self, origin: f64) -> f64 {
        if self.relative {
            self.value + origin
        } else {
            self.value
        }
    }

    /// `WorldCoordinate.parseDouble`: con `center`, un entero absoluto apunta al centro
    /// del bloque (`1` es `1.5`), como hace vanilla con x y z.
    pub fn parse_double(reader: &mut StringReader, center: bool) -> Result<Self, CommandError> {
        if reader.can_read() && reader.peek() == '^' {
            return Err(reader.error(Text::key("argument.pos.mixed")));
        }
        if !reader.can_read() {
            return Err(reader.error(Text::key("argument.pos.missing.double")));
        }
        let relative = is_relative(reader);
        let start = reader.cursor();
        let mut value = if reader.can_read() && reader.peek() != ' ' {
            reader.read_double()?
        } else {
            0.0
        };
        let text = &reader.string()[start..reader.cursor()];
        if relative && text.is_empty() {
            value = 0.0;
        }
        if !relative && !text.contains('.') && center {
            value += 0.5;
        }
        Ok(Self { relative, value })
    }

    /// `WorldCoordinate.parseInt`: absoluta entera, relativa con decimales.
    pub fn parse_int(reader: &mut StringReader) -> Result<Self, CommandError> {
        if reader.can_read() && reader.peek() == '^' {
            return Err(reader.error(Text::key("argument.pos.mixed")));
        }
        if !reader.can_read() {
            return Err(reader.error(Text::key("argument.pos.missing.int")));
        }
        let relative = is_relative(reader);
        let value = if relative {
            if reader.can_read() && reader.peek() != ' ' {
                reader.read_double()?
            } else {
                0.0
            }
        } else {
            f64::from(reader.read_int()?)
        };
        Ok(Self { relative, value })
    }
}

fn is_relative(reader: &mut StringReader) -> bool {
    if reader.peek() == '~' {
        reader.skip();
        true
    } else {
        false
    }
}

/// Dónde y hacia dónde mira la fuente del comando.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SourcePose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

/// Tres coordenadas: de mundo (`~1 64 ~`) o locales (`^ ^ ^5`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Coordinates {
    World([WorldCoordinate; 3]),
    Local { left: f64, up: f64, forwards: f64 },
}

impl Coordinates {
    /// `Vec3Argument`: con `center`, x y z enteras van al centro del bloque.
    pub fn parse_vec3(reader: &mut StringReader, center: bool) -> Result<Self, CommandError> {
        if reader.can_read() && reader.peek() == '^' {
            return Self::parse_local(reader);
        }
        let start = reader.cursor();
        let x = WorldCoordinate::parse_double(reader, center)?;
        expect_separator(reader, start, "argument.pos3d.incomplete")?;
        let y = WorldCoordinate::parse_double(reader, false)?;
        expect_separator(reader, start, "argument.pos3d.incomplete")?;
        let z = WorldCoordinate::parse_double(reader, center)?;
        Ok(Self::World([x, y, z]))
    }

    /// `BlockPosArgument`.
    pub fn parse_block_pos(reader: &mut StringReader) -> Result<Self, CommandError> {
        if reader.can_read() && reader.peek() == '^' {
            return Self::parse_local(reader);
        }
        let start = reader.cursor();
        let x = WorldCoordinate::parse_int(reader)?;
        expect_separator(reader, start, "argument.pos3d.incomplete")?;
        let y = WorldCoordinate::parse_int(reader)?;
        expect_separator(reader, start, "argument.pos3d.incomplete")?;
        let z = WorldCoordinate::parse_int(reader)?;
        Ok(Self::World([x, y, z]))
    }

    fn parse_local(reader: &mut StringReader) -> Result<Self, CommandError> {
        let start = reader.cursor();
        let left = read_local(reader, start)?;
        expect_separator(reader, start, "argument.pos3d.incomplete")?;
        let up = read_local(reader, start)?;
        expect_separator(reader, start, "argument.pos3d.incomplete")?;
        let forwards = read_local(reader, start)?;
        Ok(Self::Local { left, up, forwards })
    }

    /// Posición resultante desde la fuente (`Coordinates.getPosition`).
    pub fn position(&self, source: &SourcePose) -> (f64, f64, f64) {
        match *self {
            Coordinates::World([x, y, z]) => (x.get(source.x), y.get(source.y), z.get(source.z)),
            Coordinates::Local { left, up, forwards } => {
                let rad = std::f64::consts::PI / 180.0;
                let yaw = f64::from(source.yaw);
                let pitch = f64::from(source.pitch);
                let y_cos = ((yaw + 90.0) * rad).cos();
                let y_sin = ((yaw + 90.0) * rad).sin();
                let x_cos = (-pitch * rad).cos();
                let x_sin = (-pitch * rad).sin();
                let x_cos_up = ((-pitch + 90.0) * rad).cos();
                let x_sin_up = ((-pitch + 90.0) * rad).sin();
                let fw = (y_cos * x_cos, x_sin, y_sin * x_cos);
                let upv = (y_cos * x_cos_up, x_sin_up, y_sin * x_cos_up);
                // izquierda = -(adelante × arriba)
                let lv = (
                    -(fw.1 * upv.2 - fw.2 * upv.1),
                    -(fw.2 * upv.0 - fw.0 * upv.2),
                    -(fw.0 * upv.1 - fw.1 * upv.0),
                );
                (
                    source.x + fw.0 * forwards + upv.0 * up + lv.0 * left,
                    source.y + fw.1 * forwards + upv.1 * up + lv.1 * left,
                    source.z + fw.2 * forwards + upv.2 * up + lv.2 * left,
                )
            }
        }
    }

    /// Casilla de bloque: cada eje redondeado hacia abajo.
    pub fn block(&self, source: &SourcePose) -> (i32, i32, i32) {
        let (x, y, z) = self.position(source);
        (x.floor() as i32, y.floor() as i32, z.floor() as i32)
    }

    /// ¿Alguna coordenada es relativa? (vanilla lo usa para los avisos de `/tp`).
    pub fn is_relative(&self) -> [bool; 3] {
        match self {
            Coordinates::World([x, y, z]) => [x.relative, y.relative, z.relative],
            Coordinates::Local { .. } => [true; 3],
        }
    }
}

fn read_local(reader: &mut StringReader, start: usize) -> Result<f64, CommandError> {
    if !reader.can_read() {
        return Err(reader.error_at(Text::key("argument.pos.missing.double"), start));
    }
    if reader.peek() != '^' {
        return Err(reader.error_at(Text::key("argument.pos.mixed"), start));
    }
    reader.skip();
    if reader.can_read() && reader.peek() != ' ' {
        reader.read_double()
    } else {
        Ok(0.0)
    }
}

fn expect_separator(reader: &mut StringReader, start: usize, key: &str) -> Result<(), CommandError> {
    if !reader.can_read() || reader.peek() != ' ' {
        return Err(reader.error_at(Text::key(key), start));
    }
    reader.skip();
    Ok(())
}

/// Dos coordenadas de rotación: yaw y pitch (`RotationArgument`), cada una con `~`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rotation {
    pub yaw: WorldCoordinate,
    pub pitch: WorldCoordinate,
}

impl Rotation {
    pub fn parse(reader: &mut StringReader) -> Result<Self, CommandError> {
        let start = reader.cursor();
        if !reader.can_read() {
            return Err(reader.error(Text::key("argument.rotation.incomplete")));
        }
        let yaw = WorldCoordinate::parse_double(reader, false)?;
        if !reader.can_read() || reader.peek() != ' ' {
            return Err(reader.error_at(Text::key("argument.rotation.incomplete"), start));
        }
        reader.skip();
        let pitch = WorldCoordinate::parse_double(reader, false)?;
        Ok(Self { yaw, pitch })
    }

    pub fn resolve(&self, source: &SourcePose) -> (f32, f32) {
        (
            self.yaw.get(f64::from(source.yaw)) as f32,
            self.pitch.get(f64::from(source.pitch)) as f32,
        )
    }
}

/// Dos coordenadas x y z (`ColumnPosArgument`, `Vec2Argument`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    pub x: WorldCoordinate,
    pub z: WorldCoordinate,
}

impl Column {
    pub fn parse(reader: &mut StringReader, integer: bool) -> Result<Self, CommandError> {
        let start = reader.cursor();
        let x = if integer {
            WorldCoordinate::parse_int(reader)?
        } else {
            WorldCoordinate::parse_double(reader, true)?
        };
        if !reader.can_read() || reader.peek() != ' ' {
            return Err(reader.error_at(Text::key("argument.pos2d.incomplete"), start));
        }
        reader.skip();
        let z = if integer {
            WorldCoordinate::parse_int(reader)?
        } else {
            WorldCoordinate::parse_double(reader, true)?
        };
        Ok(Self { x, z })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str, center: bool) -> Coordinates {
        Coordinates::parse_vec3(&mut StringReader::new(text), center).unwrap()
    }

    #[test]
    fn whole_absolute_coordinates_point_at_the_block_centre() {
        let source = SourcePose::default();
        assert_eq!(parse("1 64 -2", true).position(&source), (1.5, 64.0, -1.5));
        assert_eq!(parse("1.0 64 -2.25", true).position(&source), (1.0, 64.0, -2.25));
    }

    #[test]
    fn relative_coordinates_add_to_the_source() {
        let source = SourcePose {
            x: 10.0,
            y: 70.0,
            z: -5.0,
            ..SourcePose::default()
        };
        assert_eq!(parse("~ ~1 ~-0.5", true).position(&source), (10.0, 71.0, -5.5));
    }

    #[test]
    fn local_forward_follows_the_yaw() {
        // yaw 0 mira hacia +z en Minecraft.
        let source = SourcePose::default();
        let (x, y, z) = parse("^ ^ ^2", true).position(&source);
        assert!(x.abs() < 1e-9 && y.abs() < 1e-9 && (z - 2.0).abs() < 1e-9);
        // ^1 a la izquierda con yaw 0 es +x.
        let (x, _, _) = parse("^1 ^ ^", true).position(&source);
        assert!((x - 1.0).abs() < 1e-9);
    }

    #[test]
    fn mixing_local_and_world_is_rejected() {
        assert!(Coordinates::parse_vec3(&mut StringReader::new("^ 1 ^"), true).is_err());
        assert!(Coordinates::parse_vec3(&mut StringReader::new("1 ^ 2"), true).is_err());
        assert!(Coordinates::parse_block_pos(&mut StringReader::new("1 2"), ).is_err());
    }

    #[test]
    fn block_positions_floor_relative_offsets() {
        let source = SourcePose {
            x: 0.7,
            y: 64.2,
            z: -0.3,
            ..SourcePose::default()
        };
        let pos = Coordinates::parse_block_pos(&mut StringReader::new("~ ~-1 ~")).unwrap();
        assert_eq!(pos.block(&source), (0, 63, -1));
    }
}
