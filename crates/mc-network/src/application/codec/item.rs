use crate::domain::ItemStack;

use super::{error::CodecError, reader::Reader, varint};

const MAX_COMPONENTS: i32 = 256;

pub fn write(out: &mut Vec<u8>, stack: ItemStack) {
    if stack.is_empty() {
        varint::write(out, 0);
        return;
    }
    varint::write(out, stack.count);
    varint::write(out, stack.item_id);
    varint::write(out, 0);
    varint::write(out, 0);
}

pub fn read(reader: &mut Reader<'_>) -> Result<ItemStack, CodecError> {
    let count = reader.read_varint()?;
    if count <= 0 {
        return Ok(ItemStack::empty());
    }
    let item_id = reader.read_varint()?;
    skip_components(reader)?;
    Ok(ItemStack { count, item_id })
}

fn skip_components(reader: &mut Reader<'_>) -> Result<(), CodecError> {
    let present = reader.read_varint()?;
    let removed = reader.read_varint()?;
    if !(0..=MAX_COMPONENTS).contains(&present) || !(0..=MAX_COMPONENTS).contains(&removed) {
        return Err(CodecError::TooManyComponents);
    }
    for _ in 0..present {
        let _component_type = reader.read_varint()?;
        let size = reader.read_varint()?;
        if size < 0 {
            return Err(CodecError::UnexpectedEnd);
        }
        reader.skip(usize::try_from(size).map_err(|_| CodecError::UnexpectedEnd)?)?;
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
        assert_eq!(
            read(&mut reader).unwrap(),
            ItemStack {
                count: 1,
                item_id: 2
            }
        );
    }
}
