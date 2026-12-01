//! Lee entradas de un jar (zip). Hace falta para `plugin.yml` y `fabric.mod.json`
//! sin depender de otro crate. Solo métodos almacenado (0) y deflate (8), con el
//! tamaño escrito en la cabecera local.

use std::io::Read;

use flate2::read::DeflateDecoder;

/// Una entrada descomprimida.
pub struct Entry {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Recorre las cabeceras locales. Una entrada con descriptor de datos (sin tamaño
/// en la cabecera) se salta: los jars de `jar` y `javac` escriben el tamaño.
pub fn entries(jar: &[u8]) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + 30 <= jar.len() && jar[offset..offset + 4] == [0x50, 0x4b, 0x03, 0x04] {
        let method = u16_at(jar, offset + 8);
        let flags = u16_at(jar, offset + 6);
        let compressed = u32_at(jar, offset + 18) as usize;
        let name_len = u16_at(jar, offset + 26) as usize;
        let extra_len = u16_at(jar, offset + 28) as usize;
        let name_at = offset + 30;
        let data_at = name_at + name_len + extra_len;
        if data_at > jar.len() {
            return Err("jar cortado".to_owned());
        }
        let name = String::from_utf8_lossy(&jar[name_at..name_at + name_len]).into_owned();
        // Bit 3: el tamaño va detrás de los datos. No sabemos dónde termina.
        if flags & 0x08 != 0 {
            return Err(format!("la entrada {name} no trae el tamaño en la cabecera"));
        }
        let data_end = data_at + compressed;
        if data_end > jar.len() {
            return Err(format!("la entrada {name} se sale del jar"));
        }
        let raw = &jar[data_at..data_end];
        let bytes = match method {
            0 => raw.to_vec(),
            8 => {
                let mut decoder = DeflateDecoder::new(raw);
                let mut plain = Vec::new();
                decoder
                    .read_to_end(&mut plain)
                    .map_err(|error| format!("no se pudo descomprimir {name}: {error}"))?;
                plain
            }
            other => return Err(format!("la entrada {name} usa el método {other}")),
        };
        out.push(Entry { name, bytes });
        offset = data_end;
    }
    Ok(out)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Jar mínimo, método almacenado, para las pruebas.
#[cfg(test)]
pub fn stored_jar(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut jar = Vec::new();
    for (name, bytes) in files {
        jar.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        jar.extend_from_slice(&20u16.to_le_bytes());
        jar.extend_from_slice(&0u16.to_le_bytes());
        jar.extend_from_slice(&0u16.to_le_bytes());
        jar.extend_from_slice(&0u16.to_le_bytes());
        jar.extend_from_slice(&0u16.to_le_bytes());
        jar.extend_from_slice(&0u32.to_le_bytes());
        jar.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        jar.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        jar.extend_from_slice(&(name.len() as u16).to_le_bytes());
        jar.extend_from_slice(&0u16.to_le_bytes());
        jar.extend_from_slice(name.as_bytes());
        jar.extend_from_slice(bytes);
    }
    jar
}
