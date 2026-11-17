use crate::domain::components::ComponentsRef;
use crate::domain::ItemStack;

use super::{components, error::CodecError, reader::Reader, varint};

/// `ItemStack.OPTIONAL_STREAM_CODEC`: cantidad, objeto y parche de componentes.
pub fn write(out: &mut Vec<u8>, stack: ItemStack) {
    if stack.is_empty() {
        varint::write(out, 0);
        return;
    }
    varint::write(out, stack.count);
    varint::write(out, stack.item_id);
    if stack.components.is_empty() {
        varint::write(out, 0);
        varint::write(out, 0);
    } else {
        components::write_patch(out, &stack.patch());
    }
}

/// `ItemStack.OPTIONAL_UNTRUSTED_STREAM_CODEC`: lo que manda el cliente, con cada
/// componente delimitado por su longitud.
pub fn read(reader: &mut Reader<'_>) -> Result<ItemStack, CodecError> {
    let count = reader.read_varint()?;
    if count <= 0 {
        return Ok(ItemStack::empty());
    }
    let item_id = reader.read_varint()?;
    let patch = components::read_patch(reader, true)?;
    Ok(ItemStack {
        count,
        item_id,
        components: ComponentsRef::intern(patch),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::components::{Component, DataComponentPatch};

    #[test]
    fn empty_stack_is_a_zero_count() {
        let mut out = Vec::new();
        write(&mut out, ItemStack::empty());
        assert_eq!(out, vec![0]);
        let mut reader = Reader::new(&out);
        assert_eq!(read(&mut reader).unwrap(), ItemStack::empty());
    }

    #[test]
    fn stone_stack_roundtrips_and_reads_components() {
        let mut out = Vec::new();
        write(&mut out, ItemStack::of(2));
        assert_eq!(out, vec![64, 2, 0, 0]);

        // Un componente desconocido (tipo 4: irrompible, delimitado con 2 bytes).
        let with_component = vec![1, 2, 1, 0, 4, 2, 0x0a, 0x0b];
        let mut reader = Reader::new(&with_component);
        let stack = read(&mut reader).unwrap();
        assert_eq!((stack.count, stack.item_id), (1, 2));
        assert_eq!(reader.remaining(), 0);
        assert!(!stack.components.is_empty());
    }

    #[test]
    fn a_damaged_tool_carries_its_damage() {
        let mut patch = DataComponentPatch::new();
        patch.set(Component::Damage(5));
        let stack = ItemStack {
            count: 1,
            item_id: 1052,
            components: ComponentsRef::intern(patch),
        };
        let mut out = Vec::new();
        write(&mut out, stack);
        assert_eq!(out, vec![1, 0x9c, 0x08, 1, 0, 3, 5]);
    }
}
