//! Rangos `min..max` de los selectores y de `int_range`/`float_range` (`MinMaxBounds`).

use super::error::CommandError;
use super::reader::StringReader;
use super::text::Text;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IntRange {
    pub min: Option<i32>,
    pub max: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloatRange {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// Lee el texto de un número de rango sin comerse el `..` que lo sigue.
fn read_bound(reader: &mut StringReader) -> String {
    let start = reader.cursor();
    while reader.can_read() {
        let c = reader.peek();
        if c == '.' && reader.peek_at(1) == '.' {
            break;
        }
        if StringReader::is_allowed_number(c) {
            reader.skip();
        } else {
            break;
        }
    }
    reader.string()[start..reader.cursor()].to_owned()
}

fn parse_bounds(reader: &mut StringReader) -> Result<(String, Option<String>), CommandError> {
    if !reader.can_read() {
        return Err(reader.error(Text::key("argument.range.empty")));
    }
    let low = read_bound(reader);
    let high = if reader.can_read() && reader.peek() == '.' && reader.peek_at(1) == '.' {
        reader.skip();
        reader.skip();
        Some(read_bound(reader))
    } else {
        None
    };
    Ok((low, high))
}

impl IntRange {
    pub fn parse(reader: &mut StringReader) -> Result<Self, CommandError> {
        let start = reader.cursor();
        let (low, high) = parse_bounds(reader)?;
        let number = |text: &str| -> Result<Option<i32>, CommandError> {
            if text.is_empty() {
                return Ok(None);
            }
            text.parse().map(Some).map_err(|_| {
                CommandError::syntax(
                    Text::translatable("parsing.int.invalid", vec![text.into()]),
                    reader.string(),
                    start,
                )
            })
        };
        let min = number(&low)?;
        let max = match &high {
            Some(high) => number(high)?,
            None => min,
        };
        if min.is_none() && max.is_none() {
            return Err(reader.error_at(Text::key("argument.range.empty"), start));
        }
        if let (Some(min), Some(max)) = (min, max) {
            if min > max {
                return Err(reader.error_at(Text::key("argument.range.swapped"), start));
            }
        }
        Ok(Self { min, max })
    }

    pub fn contains(&self, value: i32) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }
}

impl FloatRange {
    pub fn parse(reader: &mut StringReader) -> Result<Self, CommandError> {
        let start = reader.cursor();
        let (low, high) = parse_bounds(reader)?;
        let number = |text: &str| -> Result<Option<f64>, CommandError> {
            if text.is_empty() {
                return Ok(None);
            }
            text.parse().map(Some).map_err(|_| {
                CommandError::syntax(
                    Text::translatable("parsing.double.invalid", vec![text.into()]),
                    reader.string(),
                    start,
                )
            })
        };
        let min = number(&low)?;
        let max = match &high {
            Some(high) => number(high)?,
            None => min,
        };
        if min.is_none() && max.is_none() {
            return Err(reader.error_at(Text::key("argument.range.empty"), start));
        }
        if let (Some(min), Some(max)) = (min, max) {
            if min > max {
                return Err(reader.error_at(Text::key("argument.range.swapped"), start));
            }
        }
        Ok(Self { min, max })
    }

    pub fn contains(&self, value: f64) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }

    /// Para ángulos (`x_rotation`, `y_rotation`): los grados se llevan a [-180, 180).
    pub fn contains_wrapped(&self, degrees: f64) -> bool {
        let wrap = |value: f64| (value + 180.0).rem_euclid(360.0) - 180.0;
        let value = wrap(degrees);
        match (self.min.map(wrap), self.max.map(wrap)) {
            (Some(min), Some(max)) if min > max => value >= min || value <= max,
            (min, max) => min.is_none_or(|min| value >= min) && max.is_none_or(|max| value <= max),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(text: &str) -> IntRange {
        IntRange::parse(&mut StringReader::new(text)).unwrap()
    }

    #[test]
    fn ranges_accept_open_and_exact_bounds() {
        assert_eq!(ints("3"), IntRange { min: Some(3), max: Some(3) });
        assert_eq!(ints("..5"), IntRange { min: None, max: Some(5) });
        assert_eq!(ints("2.."), IntRange { min: Some(2), max: None });
        assert_eq!(ints("-2..4"), IntRange { min: Some(-2), max: Some(4) });
        let floats = FloatRange::parse(&mut StringReader::new("1.5..2")).unwrap();
        assert!(floats.contains(1.75) && !floats.contains(2.5));
        assert!(IntRange::parse(&mut StringReader::new("5..1")).is_err());
        assert!(IntRange::parse(&mut StringReader::new("..")).is_err());
    }
}
