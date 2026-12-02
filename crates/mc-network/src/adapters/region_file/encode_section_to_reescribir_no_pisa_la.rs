
/// Paleta en orden de aparición y los índices en `u64` (sin cruzar de uno a otro).
fn encode_section(out: &mut Vec<u8>, cells: &[u16]) {
    let mut palette: Vec<u16> = Vec::new();
    let mut lookup: HashMap<u16, u16> = HashMap::new();
    let indices: Vec<u16> = cells
        .iter()
        .map(|&state| {
            *lookup.entry(state).or_insert_with(|| {
                palette.push(state);
                (palette.len() - 1) as u16
            })
        })
        .collect();
    out.extend_from_slice(&(palette.len() as u16).to_be_bytes());
    for state in &palette {
        out.extend_from_slice(&state.to_be_bytes());
    }
    if palette.len() <= 1 {
        return;
    }
    let bits = bits_for(palette.len());
    let per_word = 64 / bits;
    for group in indices.chunks(per_word as usize) {
        let mut word = 0u64;
        for (slot, &index) in group.iter().enumerate() {
            word |= u64::from(index) << (slot as u32 * bits);
        }
        out.extend_from_slice(&word.to_be_bytes());
    }
}

/// Bits por índice de una paleta de `len` entradas (al menos uno).
fn bits_for(len: usize) -> u32 {
    (usize::BITS - (len - 1).leading_zeros()).max(1)
}

/// Lector de un registro, con errores en vez de pánicos.
struct Cursor<'a, R: Read> {
    reader: &'a mut R,
}

impl<R: Read> Cursor<'_, R> {
    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut buffer = [0u8; N];
        self.reader.read_exact(&mut buffer)?;
        Ok(buffer)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.bytes::<1>()?[0])
    }
    fn u16(&mut self) -> io::Result<u16> {
        Ok(u16::from_be_bytes(self.bytes()?))
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_be_bytes(self.bytes()?))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_be_bytes(self.bytes()?))
    }
}

/// Versión, banderas y ediciones: el principio de todo registro.
fn read_head<R: Read>(cursor: &mut Cursor<'_, R>) -> io::Result<(u8, Vec<(usize, i32)>)> {
    let version = cursor.u8()?;
    if version != RECORD_VERSION {
        return Err(invalid(format!(
            "versión de registro desconocida: {version}"
        )));
    }
    let flags = cursor.u8()?;
    let count = cursor.u32()? as usize;
    if count > 24 * SECTION_CELLS * 2 {
        return Err(invalid("demasiadas ediciones"));
    }
    let mut edits = Vec::with_capacity(count);
    for _ in 0..count {
        let index = cursor.u32()? as usize;
        let state = cursor.u32()? as i32;
        edits.push((index, state));
    }
    Ok((flags, edits))
}

/// Solo las ediciones, sin leer el terreno.
fn decode_edits<R: Read>(reader: &mut R) -> io::Result<Vec<(usize, i32)>> {
    read_head(&mut Cursor { reader }).map(|(_, edits)| edits)
}

/// Un registro completo.
pub fn decode(raw: &[u8]) -> io::Result<StoredChunk> {
    let mut reader = raw;
    let mut cursor = Cursor {
        reader: &mut reader,
    };
    let (flags, edits) = read_head(&mut cursor)?;
    if flags & FLAG_TERRAIN == 0 {
        return Ok(StoredChunk {
            terrain: None,
            edits,
        });
    }
    let mut biomes: [String; 16] = std::array::from_fn(|_| String::new());
    for biome in &mut biomes {
        let length = cursor.u16()? as usize;
        let mut bytes = vec![0u8; length];
        cursor.reader.read_exact(&mut bytes)?;
        *biome = String::from_utf8(bytes).map_err(|_| invalid("bioma no es UTF-8"))?;
    }
    let sections = cursor.u8()? as usize;
    let mut block_states = Vec::with_capacity(sections * SECTION_CELLS);
    for _ in 0..sections {
        let size = cursor.u16()? as usize;
        if size == 0 || size > SECTION_CELLS {
            return Err(invalid("paleta de sección inválida"));
        }
        let mut palette = Vec::with_capacity(size);
        for _ in 0..size {
            palette.push(cursor.u16()?);
        }
        if size == 1 {
            block_states.extend(std::iter::repeat_n(palette[0], SECTION_CELLS));
            continue;
        }
        let bits = bits_for(size);
        let per_word = (64 / bits) as usize;
        let mask = (1u64 << bits) - 1;
        let mut left = SECTION_CELLS;
        while left > 0 {
            let word = cursor.u64()?;
            for slot in 0..per_word.min(left) {
                let index = ((word >> (slot as u32 * bits)) & mask) as usize;
                let state = *palette
                    .get(index)
                    .ok_or_else(|| invalid("índice fuera de la paleta"))?;
                block_states.push(state);
            }
            left -= per_word.min(left);
        }
    }
    Ok(StoredChunk {
        terrain: Some(StoredTerrain {
            block_states,
            biomes,
            decorated: flags & FLAG_DECORATED != 0,
        }),
        edits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("mc-regions-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&path);
        path
    }

    fn sample(seed: u16, decorated: bool) -> StoredChunk {
        let block_states = (0..24 * SECTION_CELLS)
            .map(|index| match index / SECTION_CELLS {
                0 => 88,
                1..=5 => ((index as u16).wrapping_mul(seed) % 37) + 1,
                _ => 0,
            })
            .collect();
        StoredChunk {
            terrain: Some(StoredTerrain {
                block_states,
                biomes: std::array::from_fn(|cell| format!("minecraft:biome_{}", cell % 3)),
                decorated,
            }),
            edits: vec![(5, 1), (70_000, 33_774)],
        }
    }

    #[test]
    fn un_registro_va_y_vuelve_igual() {
        let chunk = sample(7, true);
        assert_eq!(decode(&encode(&chunk)).expect("decodifica"), chunk);
        let edits_only = StoredChunk {
            terrain: None,
            edits: vec![(1, 2)],
        };
        assert_eq!(
            decode(&encode(&edits_only)).expect("decodifica"),
            edits_only
        );
    }

    #[test]
    fn guarda_y_lee_chunks_de_varias_regiones() {
        let dir = temp_dir("ida-vuelta");
        let store = RegionStore::open(&dir).expect("abre");
        let a = sample(3, false);
        let b = sample(11, true);
        store.save((0, 0), &a).expect("guarda");
        store.save((-33, 40), &b).expect("guarda");
        // Reescribir un chunk no pisa a los demás.
        let a2 = sample(5, true);
        store.save((0, 0), &a2).expect("reescribe");
        drop(store);

        let store = RegionStore::open(&dir).expect("reabre");
        assert_eq!(store.load((0, 0)).expect("lee"), Some(a2));
        assert_eq!(store.load((-33, 40)).expect("lee"), Some(b));
        assert_eq!(store.load((1, 0)).expect("lee"), None);
        let mut edits = store.all_edits().expect("ediciones");
        edits.sort();
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0].0, (-33, 40));
        assert_eq!(edits[1].1, vec![(5, 1), (70_000, 33_774)]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn guardar_solo_ediciones_conserva_el_terreno() {
        let dir = temp_dir("solo-ediciones");
        let store = RegionStore::open(&dir).expect("abre");
        let full = sample(9, true);
        store.save((2, 2), &full).expect("guarda");
        let edits = StoredChunk {
            terrain: None,
            edits: vec![(42, 7)],
        };
        store.save((2, 2), &edits).expect("guarda ediciones");
        let loaded = store.load((2, 2)).expect("lee").expect("existe");
        assert_eq!(loaded.terrain, full.terrain);
        assert_eq!(loaded.edits, vec![(42, 7)]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn una_region_truncada_o_corrupta_no_tumba_la_carga() {
        let dir = temp_dir("corrupta");
        let store = RegionStore::open(&dir).expect("abre");
        store.save((0, 0), &sample(3, false)).expect("guarda");
        store.save((1, 0), &sample(4, false)).expect("guarda");
        let path = store.region_path((0, 0));
        drop(store);

        // Datos basura en medio del primer registro: zlib falla y se ignora.
        let mut bytes = fs::read(&path).expect("lee");
        let first =
            (u32::from_be_bytes(bytes[0..4].try_into().unwrap()) >> 8) as usize * SECTOR_BYTES;
        for byte in &mut bytes[first + 10..first + 200] {
            *byte = 0xAB;
        }
        fs::write(&path, &bytes).expect("escribe");
        let store = RegionStore::open(&dir).expect("reabre");
        assert_eq!(store.load((0, 0)).expect("no falla"), None);
        assert!(
            store.load((1, 0)).expect("no falla").is_some(),
            "el otro chunk sigue bien"
        );
        drop(store);

        // Archivo cortado: las entradas que salen del archivo se ignoran.
        fs::write(&path, &bytes[..SECTOR_BYTES * 2 + 100]).expect("trunca");
        let store = RegionStore::open(&dir).expect("reabre truncado");
        assert_eq!(store.load((0, 0)).expect("no falla"), None);
        assert_eq!(store.load((1, 0)).expect("no falla"), None);
        // Y se puede seguir guardando en él.
        store
            .save((1, 0), &sample(8, true))
            .expect("guarda tras el corte");
        assert_eq!(store.load((1, 0)).expect("lee"), Some(sample(8, true)));
        drop(store);

        // Cabecera cortada: el archivo se completa y queda vacío pero usable.
        fs::write(&path, &bytes[..100]).expect("trunca cabecera");
        let store = RegionStore::open(&dir).expect("reabre");
        assert_eq!(store.load((1, 0)).expect("no falla"), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reescribir_no_pisa_la_version_anterior_antes_de_la_cabecera() {
        let dir = temp_dir("sin-pisar");
        let store = RegionStore::open(&dir).expect("abre");
        store.save((0, 0), &sample(3, false)).expect("guarda");
        let first = store
            .with_region((0, 0), |file| Ok(file.offsets[0]))
            .expect("cabecera");
        store.save((0, 0), &sample(5, false)).expect("reescribe");
        let second = store
            .with_region((0, 0), |file| Ok(file.offsets[0]))
            .expect("cabecera");
        assert_ne!(
            first >> 8,
            second >> 8,
            "el registro nuevo va a otros sectores"
        );
        // La tercera escritura reutiliza el hueco que dejó la primera.
        store.save((0, 0), &sample(7, false)).expect("reescribe");
        let third = store
            .with_region((0, 0), |file| Ok(file.offsets[0]))
            .expect("cabecera");
        assert_eq!(third >> 8, first >> 8);
        let _ = fs::remove_dir_all(&dir);
    }
}
