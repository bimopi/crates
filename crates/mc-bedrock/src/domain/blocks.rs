//! Estado de bloque: id de Java 26.3 -> runtime id de Bedrock 2225.
//!
//! La tabla embebida (`tables/bedrock_blocks.bin`) la genera
//! `tools/gen_bedrock_block_table.py` a partir de `work/geyser-mappings/blocks.nbt`
//! (MIT, GeyserMC; Java 26.3 -> Bedrock 1.26.6x) y del data pack de `original/`.
//! Son 35 723 estados Java, uno por entrada; cada runtime id es el de la identidad
//! Bedrock (nombre y propiedades) con la que se cruza el estado Java. El id de estado
//! Java **nunca** se manda tal cual: para eso está este mapa.

use std::collections::{BTreeSet, HashMap};

use mc_network::domain::flat_world::MIN_Y;

/// Mapa id de estado Java -> runtime id Bedrock, y al revés.
pub struct BlockMap {
    java_to_bedrock: Vec<u32>,
    bedrock_to_java: HashMap<u32, i32>,
    /// Runtime id de piedra: a donde cae un estado Java sin pareja.
    stone: u32,
    /// Ids de estado Java sin pareja propia, contados una vez cada uno.
    fallbacks: BTreeSet<i32>,
}

impl BlockMap {
    /// Lee la tabla generada. El archivo empieza con el runtime id de piedra y sigue con un
    /// `u32` little-endian por estado Java.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 4 || !(bytes.len() - 4).is_multiple_of(4) {
            return None;
        }
        let stone = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
        let mut java_to_bedrock = Vec::with_capacity((bytes.len() - 4) / 4);
        let mut bedrock_to_java = HashMap::new();
        for (index, chunk) in bytes[4..].chunks_exact(4).enumerate() {
            let runtime = u32::from_le_bytes(chunk.try_into().ok()?);
            java_to_bedrock.push(runtime);
            bedrock_to_java.entry(runtime).or_insert(index as i32);
        }
        Some(Self {
            java_to_bedrock,
            bedrock_to_java,
            stone,
            fallbacks: BTreeSet::new(),
        })
    }

    /// La tabla de bloques del servidor, cargada una sola vez.
    pub fn shared() -> &'static BlockMap {
        static MAP: std::sync::OnceLock<BlockMap> = std::sync::OnceLock::new();
        MAP.get_or_init(|| {
            let bytes = include_bytes!("tables/bedrock_blocks.bin");
            BlockMap::from_bytes(bytes).expect("la tabla de bloques Bedrock es múltiplo de 4")
        })
    }

    /// Runtime id de un estado Java dentro de la tabla, o `None` si no está.
    fn lookup(&self, java_state: i32) -> Option<u32> {
        if java_state < 0 {
            return None;
        }
        self.java_to_bedrock.get(java_state as usize).copied()
    }

    /// Runtime id de un estado Java; un estado sin pareja cuenta una vez y escribe piedra.
    pub fn runtime_id(&self, java_state: i32) -> u32 {
        runtime_id(java_state, self)
    }

    /// Runtime id de piedra.
    pub fn stone(&self) -> u32 {
        self.stone
    }

    /// Estado Java de piedra (para los estados sin pareja).
    pub fn stone_java(&self) -> i32 {
        self.bedrock_to_java.get(&self.stone).copied().unwrap_or(1)
    }

    /// Estados Java que cayeron a piedra, contados una vez cada uno.
    pub fn fallbacks(&self) -> &BTreeSet<i32> {
        &self.fallbacks
    }
}

/// Runtime id de un estado Java; un estado sin pareja se cuenta una vez y se escribe piedra.
pub fn runtime_id(java_state: i32, map: &BlockMap) -> u32 {
    map.lookup(java_state).unwrap_or_else(|| map.stone())
}

/// Las secciones de `WorldState::chunk_block_states` pasadas a subchunks Bedrock.
///
/// Cada elemento es el *almacenamiento* paletizado de una sección (no lleva la cabecera
/// de versión: eso lo pone `play::level_chunk`). Una sección de un solo tipo sale con
/// bits por bloque 0 y un único valor; el índice de una celda sigue el orden de Bedrock
/// `(x << 8) | (z << 4) | y`, no el de Java `(y << 8) | (z << 4) | x`.
pub fn subchunks(states: &[i32], map: &BlockMap) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for cells in states.chunks(SECTION_CELLS) {
        if cells.len() < SECTION_CELLS {
            break;
        }
        let mut bedrock = vec![0u32; SECTION_CELLS];
        for y in 0..16usize {
            for z in 0..16usize {
                for x in 0..16usize {
                    let source = y * 256 + z * 16 + x;
                    let target = (x << 8) | (z << 4) | y;
                    bedrock[target] = runtime_id(cells[source], map);
                }
            }
        }
        out.push(encode_storage(&bedrock));
    }
    out
}

/// Almacenamiento paletizado de red (cabecera `(bits << 1) | 1`): un valor único si todos
/// los bloques son iguales, o los índices empaquetados en palabras de 32 bits y luego la
/// paleta, ambos con varints con signo.
fn encode_storage(cells: &[u32]) -> Vec<u8> {
    let mut palette: Vec<u32> = Vec::new();
    let mut index_of: HashMap<u32, u32> = HashMap::new();
    for &cell in cells {
        if let std::collections::hash_map::Entry::Vacant(entry) = index_of.entry(cell) {
            entry.insert(palette.len() as u32);
            palette.push(cell);
        }
    }
    let mut out = Vec::new();
    if palette.len() == 1 {
        out.push(0x01);
        put_signed_varint(&mut out, palette[0] as i32);
        return out;
    }
    let bits = needed_bits(palette.len());
    out.push((bits << 1) | 1);
    // Ningún índice cruza el límite de una palabra; los bits sobrantes quedan a cero.
    for group in cells.chunks(32 / usize::from(bits)) {
        let mut word = 0u32;
        for (slot, cell) in group.iter().enumerate() {
            word |= index_of[cell] << (slot * usize::from(bits));
        }
        out.extend_from_slice(&word.to_le_bytes());
    }
    put_signed_varint(&mut out, palette.len() as i32);
    for &id in &palette {
        put_signed_varint(&mut out, id as i32);
    }
    out
}

/// Bits por bloque con los que Bedrock empaqueta una paleta de este tamaño.
fn needed_bits(entries: usize) -> u8 {
    match entries {
        0..=2 => 1,
        3..=4 => 2,
        5..=8 => 3,
        9..=16 => 4,
        17..=32 => 5,
        33..=64 => 6,
        65..=256 => 8,
        _ => 16,
    }
}

/// VarInt con signo (zigzag) como lo usa Bedrock para los índices de paleta.
fn put_signed_varint(out: &mut Vec<u8>, value: i32) {
    let mut value = ((value << 1) ^ (value >> 31)) as u32;
    loop {
        if value & !0x7f == 0 {
            out.push(value as u8);
            return;
        }
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
}

const SECTION_CELLS: usize = 4096;

/// Índice de sección de una altura absoluta (la sección 0 empieza en `MIN_Y`).
pub fn section_index(y: i32) -> i32 {
    (y - MIN_Y).div_euclid(16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_paletas_de_ancho_irregular_no_cruzan_palabras() {
        for (entries, bits) in [(8, 3), (32, 5), (64, 6)] {
            let cells: Vec<u32> = (0..SECTION_CELLS as u32).map(|i| i % entries).collect();
            let encoded = encode_storage(&cells);
            assert_eq!(encoded[0], (bits << 1) | 1);
            assert_eq!(decode_storage(&encoded), cells);
        }
    }

    #[test]
    fn una_seccion_de_aire_es_un_subchunk_de_un_solo_tipo() {
        let map = BlockMap::shared();
        let air = vec![0i32; SECTION_CELLS];
        let sections = subchunks(&air, map);
        assert_eq!(sections.len(), 1);
        // Cabecera de red con 0 bits por bloque y el valor único: el runtime id del aire.
        let mut expected = vec![0x01];
        put_signed_varint(&mut expected, map.runtime_id(0) as i32);
        assert_eq!(sections[0], expected);
    }

    #[test]
    fn un_bloque_en_el_indice_cero_queda_en_la_esquina() {
        let map = BlockMap::shared();
        let mut states = vec![0i32; SECTION_CELLS];
        states[0] = map.stone_java();
        let sections = subchunks(&states, map);
        let values = decode_storage(&sections[0]);
        // El bloque del índice 0 de Java (0,0,0) acaba en el índice 0 de Bedrock.
        assert_eq!(values[0], map.stone());
        assert_eq!(
            values[1],
            map.runtime_id(0),
            "la celda de arriba debe ser aire"
        );
        assert_eq!(
            values.iter().filter(|&&v| v == map.stone()).count(),
            1,
            "solo debe haber una piedra"
        );
    }

    /// Deshace `encode_storage` para comprobar dónde cae cada bloque.
    fn decode_storage(bytes: &[u8]) -> Vec<u32> {
        let bits = u32::from(bytes[0] >> 1);
        if bits == 0 {
            let (value, _) = mc_network::application::codec::varint::read(&bytes[1..])
                .unwrap()
                .unwrap();
            return vec![unzigzag(value); SECTION_CELLS];
        }
        let per_word = 32 / bits as usize;
        let words = SECTION_CELLS.div_ceil(per_word);
        let mut values = Vec::with_capacity(words * per_word);
        for index in 0..words {
            let word = u32::from_le_bytes(bytes[1 + index * 4..5 + index * 4].try_into().unwrap());
            for slot in 0..per_word {
                values.push((word >> (slot as u32 * bits)) & ((1u32 << bits) - 1));
            }
        }
        let mut at = 1 + words * 4;
        let (length, used) = mc_network::application::codec::varint::read(&bytes[at..])
            .unwrap()
            .unwrap();
        at += used;
        let length = unzigzag(length) as usize;
        let mut palette = Vec::new();
        for _ in 0..length {
            let (value, used) = mc_network::application::codec::varint::read(&bytes[at..])
                .unwrap()
                .unwrap();
            at += used;
            palette.push(unzigzag(value));
        }
        values
            .iter()
            .take(SECTION_CELLS)
            .map(|&index| palette[index as usize])
            .collect()
    }

    fn unzigzag(value: i32) -> u32 {
        ((value as u32) >> 1) ^ (0u32.wrapping_sub(value as u32 & 1))
    }

    #[test]
    fn el_id_de_estado_java_no_se_manda_tal_cual() {
        let map = BlockMap::shared();
        let differing = map
            .java_to_bedrock
            .iter()
            .enumerate()
            .find(|(java, bedrock)| **bedrock != *java as u32);
        let (java, bedrock) = differing.expect("la tabla no es la identidad");
        assert_eq!(runtime_id(java as i32, map), *bedrock);
        assert_ne!(java as u32, *bedrock);
    }
}
