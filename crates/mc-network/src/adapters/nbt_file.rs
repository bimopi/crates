//! NBT de Java (big endian) comprimido con gzip: `level.dat`, `playerdata` y las
//! reglas del mundo. Lectura estricta: un archivo truncado, con bytes sobrantes o con
//! una lista de tipos mezclados se rechaza en vez de leerse a medias.

use std::io::{self, Read};
use std::path::Path;

use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use std::io::Write;

use super::atomic_file;

/// Tamaño máximo de un archivo NBT descomprimido. Evita que un archivo corrupto agote la memoria.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(Vec<Tag>),
    Compound(Vec<(String, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

impl Tag {
    fn id(&self) -> u8 {
        match self {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(_) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }

    /// Valor de una clave de un compuesto, si existe.
    pub fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(entries) => entries.iter().find(|(name, _)| name == key).map(|(_, tag)| tag),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i32> {
        match self {
            Tag::Int(value) => Some(*value),
            Tag::Byte(value) => Some(i32::from(*value)),
            Tag::Short(value) => Some(i32::from(*value)),
            _ => None,
        }
    }

    pub fn as_long(&self) -> Option<i64> {
        match self {
            Tag::Long(value) => Some(*value),
            Tag::Int(value) => Some(i64::from(*value)),
            _ => None,
        }
    }

    pub fn as_float(&self) -> Option<f32> {
        match self {
            Tag::Float(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_double(&self) -> Option<f64> {
        match self {
            Tag::Double(value) => Some(*value),
            Tag::Float(value) => Some(f64::from(*value)),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Tag::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Tag]> {
        match self {
            Tag::List(items) => Some(items),
            _ => None,
        }
    }

    fn write_payload(&self, out: &mut Vec<u8>) -> io::Result<()> {
        match self {
            Tag::Byte(value) => out.push(*value as u8),
            Tag::Short(value) => out.extend_from_slice(&value.to_be_bytes()),
            Tag::Int(value) => out.extend_from_slice(&value.to_be_bytes()),
            Tag::Long(value) => out.extend_from_slice(&value.to_be_bytes()),
            Tag::Float(value) => out.extend_from_slice(&value.to_be_bytes()),
            Tag::Double(value) => out.extend_from_slice(&value.to_be_bytes()),
            Tag::ByteArray(values) => {
                out.extend_from_slice(&length(values.len())?.to_be_bytes());
                out.extend(values.iter().map(|value| *value as u8));
            }
            Tag::String(value) => write_string(out, value)?,
            Tag::List(items) => {
                let element = items.first().map_or(0, Tag::id);
                if items.iter().any(|item| item.id() != element) {
                    return Err(invalid("lista NBT con tipos mezclados"));
                }
                out.push(element);
                out.extend_from_slice(&length(items.len())?.to_be_bytes());
                for item in items {
                    item.write_payload(out)?;
                }
            }
            Tag::Compound(entries) => {
                for (name, tag) in entries {
                    out.push(tag.id());
                    write_string(out, name)?;
                    tag.write_payload(out)?;
                }
                out.push(0);
            }
            Tag::IntArray(values) => {
                out.extend_from_slice(&length(values.len())?.to_be_bytes());
                for value in values {
                    out.extend_from_slice(&value.to_be_bytes());
                }
            }
            Tag::LongArray(values) => {
                out.extend_from_slice(&length(values.len())?.to_be_bytes());
                for value in values {
                    out.extend_from_slice(&value.to_be_bytes());
                }
            }
        }
        Ok(())
    }
}

fn length(len: usize) -> io::Result<i32> {
    i32::try_from(len).map_err(|_| invalid("demasiados elementos para NBT"))
}

fn write_string(out: &mut Vec<u8>, value: &str) -> io::Result<()> {
    let len = u16::try_from(value.len()).map_err(|_| invalid("cadena NBT demasiado larga"))?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(value.as_bytes());
    Ok(())
}

/// Lector sobre bytes con posición; cada lectura comprueba que haya datos.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> io::Result<&'a [u8]> {
        let end = self.pos.checked_add(count).filter(|end| *end <= self.data.len());
        let end = end.ok_or_else(|| invalid("NBT truncado"))?;
        let bytes = &self.data[self.pos..end];
        self.pos = end;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn length(&mut self) -> io::Result<usize> {
        let len = i32::from_be_bytes(self.array()?);
        usize::try_from(len).map_err(|_| invalid("longitud NBT negativa"))
    }

    fn string(&mut self) -> io::Result<String> {
        let len = usize::from(u16::from_be_bytes(self.array()?));
        String::from_utf8(self.take(len)?.to_vec()).map_err(|_| invalid("cadena NBT no UTF-8"))
    }

    fn payload(&mut self, id: u8) -> io::Result<Tag> {
        Ok(match id {
            1 => Tag::Byte(i8::from_be_bytes(self.array()?)),
            2 => Tag::Short(i16::from_be_bytes(self.array()?)),
            3 => Tag::Int(i32::from_be_bytes(self.array()?)),
            4 => Tag::Long(i64::from_be_bytes(self.array()?)),
            5 => Tag::Float(f32::from_be_bytes(self.array()?)),
            6 => Tag::Double(f64::from_be_bytes(self.array()?)),
            7 => {
                let len = self.length()?;
                Tag::ByteArray(self.take(len)?.iter().map(|byte| *byte as i8).collect())
            }
            8 => Tag::String(self.string()?),
            9 => {
                let element = self.array::<1>()?[0];
                let len = self.length()?;
                if len > 0 && element == 0 {
                    return Err(invalid("lista NBT no vacía sin tipo"));
                }
                let mut items = Vec::with_capacity(len.min(4096));
                for _ in 0..len {
                    items.push(self.payload(element)?);
                }
                Tag::List(items)
            }
            10 => {
                let mut entries = Vec::new();
                loop {
                    let tag = self.array::<1>()?[0];
                    if tag == 0 {
                        break;
                    }
                    let name = self.string()?;
                    entries.push((name, self.payload(tag)?));
                }
                Tag::Compound(entries)
            }
            11 => {
                let len = self.length()?;
                let mut values = Vec::with_capacity(len.min(4096));
                for _ in 0..len {
                    values.push(i32::from_be_bytes(self.array()?));
                }
                Tag::IntArray(values)
            }
            12 => {
                let len = self.length()?;
                let mut values = Vec::with_capacity(len.min(4096));
                for _ in 0..len {
                    values.push(i64::from_be_bytes(self.array()?));
                }
                Tag::LongArray(values)
            }
            other => return Err(invalid(format!("tipo NBT desconocido {other}"))),
        })
    }
}

/// Serializa un compuesto raíz sin nombre, como lo escribe Java.
pub fn to_bytes(root: &Tag) -> io::Result<Vec<u8>> {
    let Tag::Compound(_) = root else {
        return Err(invalid("la raíz NBT debe ser un compuesto"));
    };
    let mut out = vec![root.id()];
    write_string(&mut out, "")?;
    root.write_payload(&mut out)?;
    Ok(out)
}

/// Lee un compuesto raíz; rechaza bytes sobrantes.
pub fn from_bytes(data: &[u8]) -> io::Result<Tag> {
    let mut cursor = Cursor { data, pos: 0 };
    if cursor.array::<1>()?[0] != 10 {
        return Err(invalid("la raíz NBT no es un compuesto"));
    }
    cursor.string()?;
    let root = cursor.payload(10)?;
    if cursor.pos != data.len() {
        return Err(invalid("bytes sobrantes tras el NBT"));
    }
    Ok(root)
}

/// Escribe el compuesto en `path` comprimido con gzip, de forma atómica.
pub fn write_gzip(path: &Path, root: &Tag) -> io::Result<()> {
    let raw = to_bytes(root)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw)?;
    atomic_file::write_bytes(path, &encoder.finish()?)
}

/// Lee un archivo NBT comprimido con gzip.
pub fn read_gzip(path: &Path) -> io::Result<Tag> {
    let file = std::fs::File::open(path)?;
    let mut raw = Vec::new();
    GzDecoder::new(file).take(MAX_BYTES).read_to_end(&mut raw)?;
    from_bytes(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_tag_kind() -> io::Result<()> {
        let root = Tag::Compound(vec![
            ("b".into(), Tag::Byte(-3)),
            ("s".into(), Tag::Short(-300)),
            ("i".into(), Tag::Int(123_456)),
            ("l".into(), Tag::Long(-9_876_543_210)),
            ("f".into(), Tag::Float(1.5)),
            ("d".into(), Tag::Double(-2.25)),
            ("ba".into(), Tag::ByteArray(vec![1, -1])),
            ("str".into(), Tag::String("ñandú".into())),
            ("list".into(), Tag::List(vec![Tag::Int(1), Tag::Int(2)])),
            ("empty".into(), Tag::List(vec![])),
            ("ia".into(), Tag::IntArray(vec![7, -7])),
            ("la".into(), Tag::LongArray(vec![i64::MIN])),
            ("nested".into(), Tag::Compound(vec![("x".into(), Tag::Byte(1))])),
        ]);
        assert_eq!(from_bytes(&to_bytes(&root)?)?, root);
        Ok(())
    }

    #[test]
    fn rejects_truncated_trailing_and_mixed_data() {
        let root = Tag::Compound(vec![("i".into(), Tag::Int(1))]);
        let bytes = to_bytes(&root).expect("codificar");
        assert!(from_bytes(&bytes[..bytes.len() - 1]).is_err());
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(from_bytes(&extra).is_err());
        let mixed = Tag::Compound(vec![("l".into(), Tag::List(vec![Tag::Int(1), Tag::Byte(1)]))]);
        assert!(to_bytes(&mixed).is_err());
    }
}
