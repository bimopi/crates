//! Valores que van dentro de muchos paquetes: objetos y datos de entidad.

use crate::domain::version::VersionTables;

use super::wire::{skip_network_nbt, write_varint, write_varlong, Reader, WireError, WireResult};

/// Objeto de 26.3 -> objeto del cliente. Solo se traducen objetos sin componentes:
/// los ids de componente y su formato cambian en cada versión. Hoy el servidor no
/// escribe componentes; si llegan, el paquete se descarta en vez de mandar basura.
pub fn item_to_client(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    tables: &VersionTables,
) -> WireResult<()> {
    let count = reader.varint()?;
    if count <= 0 {
        write_varint(out, 0);
        return Ok(());
    }
    let item = reader.varint()?;
    let added = reader.varint()?;
    let removed = reader.varint()?;
    if added != 0 || removed != 0 {
        return Err(WireError::Untranslatable("componentes de objeto"));
    }
    write_varint(out, count);
    write_varint(out, tables.items.map(item).unwrap_or(0));
    write_varint(out, 0);
    write_varint(out, 0);
    Ok(())
}

/// Objeto que manda el cliente (creativo): con componentes con prefijo de longitud.
/// Los componentes se quitan: sus ids no coinciden entre versiones.
pub fn item_from_client(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    tables: &VersionTables,
) -> WireResult<()> {
    let count = reader.varint()?;
    if count <= 0 {
        write_varint(out, 0);
        return Ok(());
    }
    let item = reader.varint()?;
    let added = reader.length()?;
    let removed = reader.length()?;
    for _ in 0..added {
        reader.varint()?;
        let size = reader.length()?;
        reader.take(size)?;
    }
    for _ in 0..removed {
        reader.varint()?;
    }
    write_varint(out, count);
    write_varint(out, tables.items_from_client.map(item).unwrap_or(0));
    write_varint(out, 0);
    write_varint(out, 0);
    Ok(())
}

/// `HashedStack` de `CONTAINER_CLICK` (desde 1.21.5): solo cambia el id del objeto.
pub fn hashed_stack_from_client(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    tables: &VersionTables,
) -> WireResult<()> {
    let present = reader.bool()?;
    out.push(u8::from(present));
    if !present {
        return Ok(());
    }
    let item = reader.varint()?;
    write_varint(out, tables.items_from_client.map(item).unwrap_or(0));
    write_varint(out, reader.varint()?); // cantidad
    let added = reader.length()?;
    write_varint(out, added as i32);
    for _ in 0..added {
        write_varint(out, reader.varint()?);
        out.extend_from_slice(reader.take(4)?);
    }
    let removed = reader.length()?;
    write_varint(out, removed as i32);
    for _ in 0..removed {
        write_varint(out, reader.varint()?);
    }
    Ok(())
}

/// Tipo de dato de entidad que solo existe en 26.3 (ViaVersion `EntityDataTypes26_3`:
/// el 43 es nuevo; del 0 al 42 son iguales que en 26.1).
const FIRST_TYPE_ONLY_IN_26_3: i32 = 43;

/// Datos de entidad (`SET_ENTITY_DATA`): se copian, traduciendo objetos y estados de
/// bloque. Las entradas de un tipo que el cliente no tiene se quitan.
pub fn entity_data_to_client(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    tables: &VersionTables,
) -> WireResult<()> {
    loop {
        let index = reader.u8()?;
        if index == 0xff {
            out.push(0xff);
            return Ok(());
        }
        let kind = reader.varint()?;
        let mut value = Vec::new();
        match kind {
            0 | 8 => value.extend_from_slice(reader.take(1)?),
            1 | 12 | 19..=32 | 35..=38 | 42 => write_varint(&mut value, reader.varint()?),
            2 => write_varlong(&mut value, reader.varlong()?),
            3 => value.extend_from_slice(reader.take(4)?),
            4 => {
                let length = reader.length()?;
                write_varint(&mut value, length as i32);
                value.extend_from_slice(reader.take(length)?);
            }
            5 => {
                let start = reader.position();
                skip_network_nbt(reader)?;
                value.extend_from_slice(reader.since(start));
            }
            6 => {
                let present = reader.bool()?;
                value.push(u8::from(present));
                if present {
                    let start = reader.position();
                    skip_network_nbt(reader)?;
                    value.extend_from_slice(reader.since(start));
                }
            }
            7 => item_to_client(reader, &mut value, tables)?,
            9 => value.extend_from_slice(reader.take(12)?),
            10 => value.extend_from_slice(reader.take(8)?),
            11 => {
                let present = reader.bool()?;
                value.push(u8::from(present));
                if present {
                    value.extend_from_slice(reader.take(8)?);
                }
            }
            13 => {
                let present = reader.bool()?;
                value.push(u8::from(present));
                if present {
                    value.extend_from_slice(reader.take(16)?);
                }
            }
            14 => {
                let state = reader.varint()?;
                write_varint(&mut value, tables.block_states.map(state).unwrap_or(0));
            }
            15 => {
                let state = reader.varint()?;
                let mapped = if state == 0 {
                    0
                } else {
                    tables.block_states.map(state).unwrap_or(0)
                };
                write_varint(&mut value, mapped);
            }
            39 => value.extend_from_slice(reader.take(12)?),
            40 => value.extend_from_slice(reader.take(16)?),
            FIRST_TYPE_ONLY_IN_26_3 => {
                reader.varint()?;
                continue;
            }
            _ => return Err(WireError::Untranslatable("tipo de dato de entidad")),
        }
        out.push(index);
        write_varint(out, kind);
        out.extend_from_slice(&value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::version::JavaTarget;

    #[test]
    fn a_plain_item_keeps_its_count_and_maps_its_id() {
        let tables = JavaTarget::V26_2.tables();
        // 64 de piedra (id 1 en 26.3), sin componentes.
        let mut out = Vec::new();
        item_to_client(&mut Reader::new(&[64, 1, 0, 0]), &mut out, tables).unwrap();
        assert_eq!(out, vec![64, tables.items.map(1).unwrap() as u8, 0, 0]);
        let mut out = Vec::new();
        item_to_client(&mut Reader::new(&[0]), &mut out, tables).unwrap();
        assert_eq!(out, vec![0]);
        assert!(item_to_client(&mut Reader::new(&[1, 1, 1, 0]), &mut Vec::new(), tables).is_err());
    }

    #[test]
    fn the_item_entity_data_of_the_server_is_rewritten() {
        let tables = JavaTarget::V26_1.tables();
        // Lo que escribe `SetItemEntity`: índice 8, tipo 7 (objeto), objeto y fin.
        let bytes = [8, 7, 1, 1, 0, 0, 0xff];
        let mut out = Vec::new();
        entity_data_to_client(&mut Reader::new(&bytes), &mut out, tables).unwrap();
        assert_eq!(
            out,
            vec![8, 7, 1, tables.items.map(1).unwrap() as u8, 0, 0, 0xff]
        );
    }
}
