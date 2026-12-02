//! Plantillas de estructura (`structure/*.nbt`) y la característica `template`
//! (`TemplateFeature`), con la que vanilla pone, por ejemplo, el pozo del desierto.
//!
//! Lee el NBT comprimido con gzip de la plantilla: su tamaño, la paleta de estados y
//! la lista de bloques. Al colocarla gira la plantilla (uno de los cuatro giros, al
//! azar), la centra como `getRotatedOffset` y pone sus bloques. Las entidades de bloque
//! (el botín de la arena sospechosa) aún no existen en el servidor.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use super::blocks::BlockRegistry;
use super::model::Ctx;
use super::random::BitRandom;

type Pos = (i32, i32, i32);

/// Una etiqueta NBT: solo lo que usan las plantillas.
#[derive(Debug, Clone, PartialEq)]
pub enum Nbt {
    Int(i64),
    Float(f64),
    String(String),
    List(Vec<Nbt>),
    Compound(HashMap<String, Nbt>),
    Bytes(Vec<i64>),
}

impl Nbt {
    fn get(&self, key: &str) -> Option<&Nbt> {
        match self {
            Nbt::Compound(map) => map.get(key),
            _ => None,
        }
    }

    fn as_int(&self) -> Option<i64> {
        match self {
            Nbt::Int(value) => Some(*value),
            _ => None,
        }
    }

    fn as_list(&self) -> &[Nbt] {
        match self {
            Nbt::List(items) => items,
            _ => &[],
        }
    }
}

struct NbtReader<'a> {
    data: &'a [u8],
    at: usize,
}

impl NbtReader<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8], String> {
        let end = self
            .at
            .checked_add(count)
            .filter(|end| *end <= self.data.len())
            .ok_or("NBT truncado")?;
        let out = &self.data[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn i16(&mut self) -> Result<i16, String> {
        let bytes = self.take(2)?;
        Ok(i16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn i32(&mut self) -> Result<i32, String> {
        let bytes = self.take(4)?;
        Ok(i32::from_be_bytes(
            bytes.try_into().map_err(|_| "NBT truncado")?,
        ))
    }

    fn i64(&mut self) -> Result<i64, String> {
        let bytes = self.take(8)?;
        Ok(i64::from_be_bytes(
            bytes.try_into().map_err(|_| "NBT truncado")?,
        ))
    }

    fn string(&mut self) -> Result<String, String> {
        let length = self.i16()? as u16 as usize;
        let bytes = self.take(length)?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn length(&mut self) -> Result<usize, String> {
        let length = self.i32()?;
        usize::try_from(length).map_err(|_| "longitud NBT negativa".to_owned())
    }

    fn payload(&mut self, tag: u8, depth: usize) -> Result<Nbt, String> {
        if depth > 64 {
            return Err("NBT demasiado anidado".to_owned());
        }
        Ok(match tag {
            1 => Nbt::Int(i64::from(self.u8()? as i8)),
            2 => Nbt::Int(i64::from(self.i16()?)),
            3 => Nbt::Int(i64::from(self.i32()?)),
            4 => Nbt::Int(self.i64()?),
            5 => Nbt::Float(f64::from(f32::from_bits(self.i32()? as u32))),
            6 => Nbt::Float(f64::from_bits(self.i64()? as u64)),
            7 => {
                let length = self.length()?;
                Nbt::Bytes(
                    self.take(length)?
                        .iter()
                        .map(|byte| i64::from(*byte as i8))
                        .collect(),
                )
            }
            8 => Nbt::String(self.string()?),
            9 => {
                let element = self.u8()?;
                let length = self.length()?;
                let mut items = Vec::with_capacity(length.min(4096));
                for _ in 0..length {
                    items.push(self.payload(element, depth + 1)?);
                }
                Nbt::List(items)
            }
            10 => {
                let mut map = HashMap::new();
                loop {
                    let tag = self.u8()?;
                    if tag == 0 {
                        break;
                    }
                    let name = self.string()?;
                    map.insert(name, self.payload(tag, depth + 1)?);
                }
                Nbt::Compound(map)
            }
            11 => {
                let length = self.length()?;
                let mut items = Vec::with_capacity(length.min(4096));
                for _ in 0..length {
                    items.push(i64::from(self.i32()?));
                }
                Nbt::Bytes(items)
            }
            12 => {
                let length = self.length()?;
                let mut items = Vec::with_capacity(length.min(4096));
                for _ in 0..length {
                    items.push(self.i64()?);
                }
                Nbt::Bytes(items)
            }
            other => return Err(format!("etiqueta NBT desconocida {other}")),
        })
    }
}

/// Lee un NBT sin comprimir (la etiqueta raíz con su nombre).
pub fn parse_nbt(data: &[u8]) -> Result<Nbt, String> {
    let mut reader = NbtReader { data, at: 0 };
    let tag = reader.u8()?;
    let _name = reader.string()?;
    reader.payload(tag, 0)
}

/// Una plantilla ya traducida a estados de este servidor.
#[derive(Debug, Clone)]
pub struct Template {
    pub size: Pos,
    pub blocks: Vec<(Pos, i32)>,
}

impl Template {
    /// Lee `structure/<ruta>.nbt` (gzip) y traduce la paleta.
    pub fn load(data_root: &Path, id: &str, registry: &BlockRegistry) -> Result<Self, String> {
        let path_part = id.split_once(':').map_or(id, |(_, path)| path);
        let path = data_root.join("structure").join(format!("{path_part}.nbt"));
        let compressed =
            std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(compressed.as_slice())
            .read_to_end(&mut raw)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let root = parse_nbt(&raw)?;
        let size_list: Vec<i64> = root
            .get("size")
            .map(|size| size.as_list().iter().filter_map(Nbt::as_int).collect())
            .unwrap_or_default();
        let size = match size_list[..] {
            [x, y, z] => (x as i32, y as i32, z as i32),
            _ => (0, 0, 0),
        };
        let palette: Vec<Option<i32>> = root
            .get("palette")
            .map(|palette| {
                palette
                    .as_list()
                    .iter()
                    .map(|entry| {
                        // 26.3 escribe `id`/`properties`; las plantillas antiguas, `Name`/`Properties`.
                        let Some(Nbt::String(name)) = entry.get("id").or_else(|| entry.get("Name"))
                        else {
                            return None;
                        };
                        if name == "minecraft:structure_void" {
                            return None;
                        }
                        let props: Vec<(String, String)> =
                            match entry.get("properties").or_else(|| entry.get("Properties")) {
                                Some(Nbt::Compound(map)) => map
                                    .iter()
                                    .filter_map(|(key, value)| match value {
                                        Nbt::String(text) => Some((key.clone(), text.clone())),
                                        _ => None,
                                    })
                                    .collect(),
                                _ => Vec::new(),
                            };
                        registry.state_with(name, &props)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut blocks = Vec::new();
        for block in root.get("blocks").map(Nbt::as_list).unwrap_or(&[]) {
            let pos: Vec<i64> = block
                .get("pos")
                .map(|pos| pos.as_list().iter().filter_map(Nbt::as_int).collect())
                .unwrap_or_default();
            let Some(state_index) = block.get("state").and_then(Nbt::as_int) else {
                continue;
            };
            let (Some(Some(state)), &[x, y, z]) = (palette.get(state_index as usize), &pos[..])
            else {
                continue;
            };
            blocks.push(((x as i32, y as i32, z as i32), *state));
        }
        Ok(Self { size, blocks })
    }
}

/// `Rotation`: ninguno, 90° horario, 180° y 90° antihorario (el orden de `values()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rotation {
    None,
    Clockwise90,
    Clockwise180,
    CounterClockwise90,
}

impl Rotation {
    pub const ALL: [Rotation; 4] = [
        Rotation::None,
        Rotation::Clockwise90,
        Rotation::Clockwise180,
        Rotation::CounterClockwise90,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "none" => Self::None,
            "clockwise_90" => Self::Clockwise90,
            "180" => Self::Clockwise180,
            "counterclockwise_90" => Self::CounterClockwise90,
            _ => return None,
        })
    }

    /// `StructureTemplate.transform` con el pivote en el origen.
    pub fn apply(self, (x, y, z): Pos) -> Pos {
        match self {
            Self::None => (x, y, z),
            Self::Clockwise90 => (-z, y, x),
            Self::Clockwise180 => (-x, y, -z),
            Self::CounterClockwise90 => (z, y, -x),
        }
    }
}

/// Una entrada de `template`: qué plantilla y con qué giros posibles.
#[derive(Debug, Clone)]
pub struct TemplateEntry {
    pub template: Template,
    pub rotations: Vec<Rotation>,
}

/// `TemplateFeature.place`.
pub fn place_template(
    ctx: &mut Ctx<'_, '_>,
    entries: &[(TemplateEntry, i32)],
    origin: Pos,
) -> bool {
    let Some(entry) = super::model::pick_weighted(entries, ctx.random) else {
        return false;
    };
    if entry.rotations.is_empty() {
        return false;
    }
    let rotation =
        entry.rotations[ctx.random.next_int_bounded(entry.rotations.len() as i32) as usize];
    let size = entry.template.size;
    // `getRotatedOffset`: el giro del oeste por la mitad del ancho y del norte por la
    // mitad del fondo, para que la plantilla quede centrada en el origen.
    let west = rotation.apply((-1, 0, 0));
    let north = rotation.apply((0, 0, -1));
    let start = (
        origin.0 + west.0 * (size.0 / 2) + north.0 * (size.2 / 2),
        origin.1,
        origin.2 + west.2 * (size.0 / 2) + north.2 * (size.2 / 2),
    );
    for (pos, state) in &entry.template.blocks {
        let rotated = rotation.apply(*pos);
        ctx.set(
            start.0 + rotated.0,
            start.1 + rotated.1,
            start.2 + rotated.2,
            *state,
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_un_nbt_pequeño() {
        // Compuesto raíz "" con un entero "a" = 7 y una lista "l" de dos enteros.
        let data = [
            10, 0, 0, 3, 0, 1, b'a', 0, 0, 0, 7, 9, 0, 1, b'l', 3, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0,
            2, 0,
        ];
        let root = parse_nbt(&data).expect("nbt");
        assert_eq!(root.get("a").and_then(Nbt::as_int), Some(7));
        assert_eq!(root.get("l").map(|l| l.as_list().len()), Some(2));
    }

    #[test]
    fn los_giros_son_los_de_vanilla() {
        assert_eq!(Rotation::Clockwise90.apply((1, 0, 0)), (0, 0, 1));
        assert_eq!(Rotation::Clockwise180.apply((1, 2, 3)), (-1, 2, -3));
        assert_eq!(Rotation::CounterClockwise90.apply((1, 0, 0)), (0, 0, -1));
    }

    #[test]
    fn el_pozo_del_desierto_se_lee() {
        let Some(root) = super::super::tests::data_root() else {
            return;
        };
        let Some(registry) = super::super::blocks::tests::registry() else {
            return;
        };
        let well = Template::load(&root, "minecraft:desert_well/well", &registry).expect("pozo");
        assert!(well.size.1 > 0);
        assert!(
            well.blocks
                .iter()
                .any(|(_, state)| registry.is(*state, "minecraft:water")),
            "el pozo lleva agua"
        );
    }
}
