//! Ids de red de los objetos de Bedrock 2225, leídos del mismo `ItemRegistry` que
//! se manda al cliente (`items_2225.bin`). El id de Java se busca por nombre.

use std::collections::HashMap;
use std::sync::OnceLock;

use mc_registry::domain::item_registry;

const REGISTRY: &[u8] = include_bytes!("items_2225.bin");

struct Table {
    by_name: HashMap<String, i16>,
    by_id: HashMap<i16, i32>,
}

/// Id de red de Bedrock del objeto Java, si el registro 2225 lo nombra igual.
pub fn network_id(java_item: i32) -> Option<i16> {
    let name = item_registry::item_name(java_item)?;
    table().by_name.get(&format!("minecraft:{name}")).copied()
}

/// Id de protocolo Java del id de red de Bedrock.
pub fn java_id(network: i16) -> Option<i32> {
    table().by_id.get(&network).copied()
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| parse(REGISTRY).expect("items_2225.bin"))
}

fn parse(bytes: &[u8]) -> Result<Table, ()> {
    let mut cursor = Cursor { data: bytes, at: 0 };
    let count = cursor.var_u32().ok_or(())? as usize;
    let mut by_name = HashMap::with_capacity(count);
    let mut by_id = HashMap::with_capacity(count);
    for _ in 0..count {
        let name = cursor.string().ok_or(())?;
        let id = cursor.i16_le().ok_or(())?;
        cursor.u8().ok_or(())?; // basado en componentes
        cursor.var_u32().ok_or(())?; // versión del objeto
        cursor.skip_nbt().ok_or(())?;
        if let Some(java) = item_registry::item_id(&name) {
            by_id.insert(id, java);
        }
        by_name.insert(name, id);
    }
    if cursor.at != cursor.data.len() {
        return Err(());
    }
    Ok(Table { by_name, by_id })
}

struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn u8(&mut self) -> Option<u8> {
        let byte = *self.data.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    fn i16_le(&mut self) -> Option<i16> {
        let bytes = self.data.get(self.at..self.at + 2)?;
        self.at += 2;
        Some(i16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn var_u32(&mut self) -> Option<u32> {
        let mut value = 0u32;
        for shift in 0..5 {
            let byte = self.u8()?;
            value |= u32::from(byte & 0x7f) << (shift * 7);
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    fn string(&mut self) -> Option<String> {
        let len = self.var_u32()? as usize;
        let bytes = self.data.get(self.at..self.at + len)?;
        self.at += len;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    /// NBT de red de Bedrock: tipo, nombre (longitud en varint) y carga.
    /// Un entero es zigzag y una cadena es varint, no el NBT clásico de 16 bits.
    /// El compuesto vacío del registro es `10 00 00` (tipo, nombre vacío, fin).
    fn skip_nbt(&mut self) -> Option<()> {
        let tag = self.u8()?;
        self.skip_string()?;
        self.skip_payload(tag)
    }

    fn skip_payload(&mut self, tag: u8) -> Option<()> {
        match tag {
            0 => Some(()),
            1 => {
                self.u8()?;
                Some(())
            }
            2 => {
                self.i16_le()?;
                Some(())
            }
            3 => {
                self.zigzag()?;
                Some(())
            }
            5 => {
                self.at = self.at.checked_add(4)?;
                Some(())
            }
            8 => {
                self.skip_string()?;
                Some(())
            }
            9 => {
                let inner = self.u8()?;
                let len = self.zigzag()?;
                if len < 0 {
                    return None;
                }
                for _ in 0..len {
                    self.skip_payload(inner)?;
                }
                Some(())
            }
            10 => {
                loop {
                    let inner = self.u8()?;
                    if inner == 0 {
                        break;
                    }
                    self.skip_string()?;
                    self.skip_payload(inner)?;
                }
                Some(())
            }
            _ => None,
        }
    }

    fn skip_string(&mut self) -> Option<()> {
        let len = self.var_u32()? as usize;
        self.at = self.at.checked_add(len)?;
        Some(())
    }

    fn zigzag(&mut self) -> Option<i32> {
        let value = self.var_u32()?;
        Some(((value >> 1) as i32) ^ -((value & 1) as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_registro_2225_se_lee_entero_y_la_piedra_tiene_id() {
        let table = parse(REGISTRY).expect("registro");
        assert_eq!(table.by_name.len(), 2080);
        let stone = item_registry::item_id("stone").unwrap();
        let network = network_id(stone).unwrap();
        assert_ne!(network, 0);
        assert_eq!(java_id(network), Some(stone));
    }
}
