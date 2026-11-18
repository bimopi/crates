use crate::domain::ItemStack;

use super::{error::CodecError, reader::Reader, varint};

const MAX_COMPONENTS: i32 = 256;
/// Ids de `DataComponents` en 26.3 (orden de registro).
const COMPONENT_DAMAGE: i32 = 3;
const COMPONENT_POTION_CONTENTS: i32 = 53;

/// Pila para el cliente (`ItemStack.OPTIONAL_STREAM_CODEC`): los componentes van
/// sin longitud delante (`DataComponentPatch.STREAM_CODEC`).
pub fn write(out: &mut Vec<u8>, stack: ItemStack) {
    if stack.is_empty() {
        varint::write(out, 0);
        return;
    }
    varint::write(out, stack.count);
    varint::write(out, stack.item_id);
    let present = i32::from(stack.damage > 0) + i32::from(stack.potion.is_some());
    varint::write(out, present);
    varint::write(out, 0);
    if stack.damage > 0 {
        varint::write(out, COMPONENT_DAMAGE);
        varint::write(out, stack.damage);
    }
    if let Some(potion) = stack.potion {
        varint::write(out, COMPONENT_POTION_CONTENTS);
        write_potion_contents(out, potion);
    }
}

/// `PotionContents.STREAM_CODEC`: poción opcional, color opcional, efectos propios
/// (ninguno) y nombre opcional.
fn write_potion_contents(out: &mut Vec<u8>, potion: i32) {
    out.push(1);
    varint::write(out, potion);
    out.push(0);
    varint::write(out, 0);
    out.push(0);
}

/// Pila que manda el cliente (`OPTIONAL_UNTRUSTED_STREAM_CODEC`): cada componente
/// lleva su longitud. Se leen el desgaste y la poción y se saltan los demás.
pub fn read(reader: &mut Reader<'_>) -> Result<ItemStack, CodecError> {
    let count = reader.read_varint()?;
    if count <= 0 {
        return Ok(ItemStack::empty());
    }
    let item_id = reader.read_varint()?;
    let mut stack = ItemStack::new(item_id, count);
    read_components(reader, &mut stack)?;
    Ok(stack)
}

fn read_components(reader: &mut Reader<'_>, stack: &mut ItemStack) -> Result<(), CodecError> {
    let present = reader.read_varint()?;
    let removed = reader.read_varint()?;
    if !(0..=MAX_COMPONENTS).contains(&present) || !(0..=MAX_COMPONENTS).contains(&removed) {
        return Err(CodecError::TooManyComponents);
    }
    for _ in 0..present {
        let component_type = reader.read_varint()?;
        let size = reader.read_varint()?;
        let size = usize::try_from(size).map_err(|_| CodecError::UnexpectedEnd)?;
        let bytes = reader.read_bytes(size)?;
        let mut value = Reader::new(bytes);
        match component_type {
            COMPONENT_DAMAGE => stack.damage = value.read_varint()?.max(0),
            COMPONENT_POTION_CONTENTS if value.read_u8()? != 0 => {
                stack.potion = Some(value.read_varint()?);
            }
            _ => {}
        }
    }
    for _ in 0..removed {
        let _component_type = reader.read_varint()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ItemStack;

    #[test]
    fn empty_stack_is_a_zero_count() {
        let mut out = Vec::new();
        write(&mut out, ItemStack::empty());
        assert_eq!(out, vec![0]);
        let mut reader = Reader::new(&out);
        assert_eq!(read(&mut reader).unwrap(), ItemStack::empty());
    }

    #[test]
    fn stone_stack_roundtrips_and_skips_components() {
        let mut out = Vec::new();
        write(&mut out, ItemStack::of(2));
        assert_eq!(out, vec![64, 2, 0, 0]);

        let with_component = vec![1, 2, 1, 0, 4, 2, 0x0a, 0x0b];
        let mut reader = Reader::new(&with_component);
        assert_eq!(read(&mut reader).unwrap(), ItemStack::new(2, 1));
    }

    #[test]
    fn damage_and_potion_travel_as_components() {
        let mut out = Vec::new();
        let worn = ItemStack {
            damage: 300,
            ..ItemStack::one(900)
        };
        write(&mut out, worn);
        // 1, id 900 (0x84 0x07), 1 presente, 0 quitados, componente 3 = 300 (0xac 0x02).
        assert_eq!(out, vec![1, 0x84, 0x07, 1, 0, 3, 0xac, 0x02]);

        let mut out = Vec::new();
        let potion = ItemStack {
            potion: Some(25),
            ..ItemStack::one(100)
        };
        write(&mut out, potion);
        assert_eq!(out, vec![1, 100, 1, 0, 53, 1, 25, 0, 0, 0]);

        // Del cliente llegan con su longitud delante.
        let creative = vec![1, 100, 2, 0, 3, 1, 7, 53, 5, 1, 25, 0, 0, 0];
        let mut reader = Reader::new(&creative);
        let read_back = read(&mut reader).unwrap();
        assert_eq!(read_back.damage, 7);
        assert_eq!(read_back.potion, Some(25));
    }
}
