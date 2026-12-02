//! Códec de red de los componentes de objeto (`DataComponentPatch.STREAM_CODEC`).
//!
//! Hacia el cliente va sin delimitar: tipo y valor seguidos. Del cliente llega
//! delimitado (`DELIMITED_STREAM_CODEC`, el de `OPTIONAL_UNTRUSTED_STREAM_CODEC`):
//! cada valor lleva delante su longitud. Así un componente que no se entiende se
//! guarda en crudo y vuelve al cliente idéntico.

use crate::domain::components::enchantment_ids::{
    enchantment_id, enchantment_name, potion_id, potion_name,
};
use crate::domain::components::{
    ids, Component, DataComponentPatch, Enchantments, PatchEntry, PotionContents, Text,
};
use crate::domain::ItemStack;

use super::{error::CodecError, reader::Reader, varint};

/// Límite de vanilla para listas de componentes y de casillas.
const MAX_ENTRIES: i32 = 256;
/// Profundidad máxima de NBT que se acepta (vanilla: 512).
const MAX_NBT_DEPTH: usize = 512;

pub fn write_patch(out: &mut Vec<u8>, patch: &DataComponentPatch) {
    let set: Vec<&Component> = patch
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            PatchEntry::Set(component) => Some(component),
            PatchEntry::Removed(_) => None,
        })
        .collect();
    let removed: Vec<i32> = patch
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            PatchEntry::Removed(type_id) => Some(*type_id),
            PatchEntry::Set(_) => None,
        })
        .collect();
    varint::write(out, set.len() as i32);
    varint::write(out, removed.len() as i32);
    for component in set {
        varint::write(out, component.type_id());
        write_value(out, component);
    }
    for type_id in removed {
        varint::write(out, type_id);
    }
}

fn write_enchantments(out: &mut Vec<u8>, enchantments: &Enchantments) {
    let known: Vec<(i32, i32)> = enchantments
        .0
        .iter()
        .filter_map(|(name, level)| enchantment_id(name).map(|id| (id, *level)))
        .collect();
    varint::write(out, known.len() as i32);
    for (id, level) in known {
        varint::write(out, id);
        varint::write(out, level);
    }
}

fn write_value(out: &mut Vec<u8>, component: &Component) {
    match component {
        Component::MaxStackSize(value)
        | Component::MaxDamage(value)
        | Component::Damage(value)
        | Component::Rarity(value)
        | Component::RepairCost(value) => varint::write(out, *value),
        Component::Unbreakable => {}
        Component::CustomName(text) | Component::ItemName(text) => out.extend_from_slice(&text.0),
        Component::Lore(lines) => {
            varint::write(out, lines.len() as i32);
            for line in lines {
                out.extend_from_slice(&line.0);
            }
        }
        Component::Enchantments(enchantments) | Component::StoredEnchantments(enchantments) => {
            write_enchantments(out, enchantments)
        }
        Component::EnchantmentGlintOverride(value) => out.push(u8::from(*value)),
        Component::DyedColor(rgb) => out.extend_from_slice(&rgb.to_be_bytes()),
        Component::PotionContents(contents) => {
            match contents.potion.as_deref().and_then(potion_id) {
                Some(id) => {
                    out.push(1);
                    varint::write(out, id);
                }
                None => out.push(0),
            }
            match contents.custom_color {
                Some(color) => {
                    out.push(1);
                    out.extend_from_slice(&color.to_be_bytes());
                }
                None => out.push(0),
            }
            // Sin efectos propios ni nombre propio.
            varint::write(out, 0);
            out.push(0);
        }
        Component::Container(items) => {
            varint::write(out, items.len() as i32);
            for stack in items {
                if stack.is_empty() {
                    out.push(0);
                } else {
                    // `ItemStackTemplate`: objeto, cantidad y parche.
                    out.push(1);
                    varint::write(out, stack.item_id);
                    varint::write(out, stack.count);
                    write_patch(out, &stack.patch());
                }
            }
        }
        Component::Raw { bytes, .. } => out.extend_from_slice(bytes),
    }
}

/// Lee un parche. Con `delimited`, cada valor lleva su longitud (lo que manda el cliente).
pub fn read_patch(
    reader: &mut Reader<'_>,
    delimited: bool,
) -> Result<DataComponentPatch, CodecError> {
    let present = reader.read_varint()?;
    let removed = reader.read_varint()?;
    if !(0..=MAX_ENTRIES).contains(&present) || !(0..=MAX_ENTRIES).contains(&removed) {
        return Err(CodecError::TooManyComponents);
    }
    let mut patch = DataComponentPatch::new();
    for _ in 0..present {
        let type_id = reader.read_varint()?;
        if !(0..ids::COUNT).contains(&type_id) {
            return Err(CodecError::TooManyComponents);
        }
        if delimited {
            let size = reader.read_varint()?;
            let size = usize::try_from(size).map_err(|_| CodecError::UnexpectedEnd)?;
            let bytes = reader.read_bytes(size)?;
            let mut value = Reader::new(bytes);
            // Si el valor no se entiende entero, se guarda en crudo.
            let component = match read_value(&mut value, type_id) {
                Ok(Some(component)) if value.remaining() == 0 => component,
                _ => Component::Raw {
                    type_id,
                    bytes: bytes.to_vec(),
                },
            };
            patch.set(component);
        } else {
            match read_value(reader, type_id)? {
                Some(component) => patch.set(component),
                None => return Err(CodecError::TooManyComponents),
            }
        }
    }
    for _ in 0..removed {
        let type_id = reader.read_varint()?;
        if !(0..ids::COUNT).contains(&type_id) {
            return Err(CodecError::TooManyComponents);
        }
        patch.remove(type_id);
    }
    Ok(patch)
}

fn read_enchantments(reader: &mut Reader<'_>) -> Result<Enchantments, CodecError> {
    let count = reader.read_varint()?;
    if !(0..=MAX_ENTRIES).contains(&count) {
        return Err(CodecError::TooManyComponents);
    }
    let mut enchantments = Enchantments::default();
    for _ in 0..count {
        let id = reader.read_varint()?;
        let level = reader.read_varint()?;
        let name = enchantment_name(id).ok_or(CodecError::TooManyComponents)?;
        enchantments.set(&name, level);
    }
    Ok(enchantments)
}

fn read_text(reader: &mut Reader<'_>) -> Result<Text, CodecError> {
    let length = nbt_tag_length(reader.rest(), 0).ok_or(CodecError::UnexpectedEnd)?;
    Ok(Text(reader.read_bytes(length)?.to_vec()))
}

/// Lee el valor de un componente conocido. `None` si el tipo no se interpreta.
fn read_value(reader: &mut Reader<'_>, type_id: i32) -> Result<Option<Component>, CodecError> {
    let component = match type_id {
        ids::MAX_STACK_SIZE => Component::MaxStackSize(reader.read_varint()?),
        ids::MAX_DAMAGE => Component::MaxDamage(reader.read_varint()?),
        ids::DAMAGE => Component::Damage(reader.read_varint()?),
        ids::UNBREAKABLE => Component::Unbreakable,
        ids::CUSTOM_NAME => Component::CustomName(read_text(reader)?),
        ids::ITEM_NAME => Component::ItemName(read_text(reader)?),
        ids::LORE => {
            let count = reader.read_varint()?;
            if !(0..=MAX_ENTRIES).contains(&count) {
                return Err(CodecError::TooManyComponents);
            }
            let mut lines = Vec::with_capacity(count as usize);
            for _ in 0..count {
                lines.push(read_text(reader)?);
            }
            Component::Lore(lines)
        }
        ids::RARITY => Component::Rarity(reader.read_varint()?),
        ids::ENCHANTMENTS => Component::Enchantments(read_enchantments(reader)?),
        ids::STORED_ENCHANTMENTS => Component::StoredEnchantments(read_enchantments(reader)?),
        ids::REPAIR_COST => Component::RepairCost(reader.read_varint()?),
        ids::ENCHANTMENT_GLINT_OVERRIDE => Component::EnchantmentGlintOverride(reader.read_bool()?),
        ids::DYED_COLOR => Component::DyedColor(reader.read_i32()?),
        ids::POTION_CONTENTS => {
            let potion = if reader.read_bool()? {
                Some(
                    potion_name(reader.read_varint()?)
                        .ok_or(CodecError::TooManyComponents)?
                        .to_owned(),
                )
            } else {
                None
            };
            let custom_color = if reader.read_bool()? {
                Some(reader.read_i32()?)
            } else {
                None
            };
            // Con efectos propios o nombre propio no se interpreta: queda en crudo.
            if reader.read_varint()? != 0 || reader.read_bool()? {
                return Ok(None);
            }
            Component::PotionContents(PotionContents {
                potion,
                custom_color,
            })
        }
        ids::CONTAINER => {
            let count = reader.read_varint()?;
            if !(0..=MAX_ENTRIES).contains(&count) {
                return Err(CodecError::TooManyComponents);
            }
            let mut items = Vec::with_capacity(count as usize);
            for _ in 0..count {
                if reader.read_bool()? {
                    let item_id = reader.read_varint()?;
                    let count = reader.read_varint()?;
                    let patch = read_patch(reader, false)?;
                    items.push(ItemStack {
                        count,
                        item_id,
                        components: crate::domain::components::ComponentsRef::intern(patch),
                    });
                } else {
                    items.push(ItemStack::empty());
                }
            }
            Component::Container(items)
        }
        _ => return Ok(None),
    };
    Ok(Some(component))
}

/// Longitud en bytes de una etiqueta NBT de red (tipo + carga, sin nombre).
pub fn nbt_tag_length(bytes: &[u8], depth: usize) -> Option<usize> {
    let kind = *bytes.first()?;
    payload_length(kind, bytes.get(1..)?, depth).map(|length| length + 1)
}

fn payload_length(kind: u8, bytes: &[u8], depth: usize) -> Option<usize> {
    if depth > MAX_NBT_DEPTH {
        return None;
    }
    let u16_at = |at: usize| -> Option<usize> {
        Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]) as usize)
    };
    let i32_at = |at: usize| -> Option<usize> {
        let raw = i32::from_be_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
            *bytes.get(at + 2)?,
            *bytes.get(at + 3)?,
        ]);
        usize::try_from(raw).ok()
    };
    let length = match kind {
        0 => 0,
        1 => 1,
        2 => 2,
        3 | 5 => 4,
        4 | 6 => 8,
        7 => 4 + i32_at(0)?,
        8 => 2 + u16_at(0)?,
        9 => {
            let element = *bytes.first()?;
            let count = i32_at(1)?;
            let mut at = 5;
            for _ in 0..count {
                at += payload_length(element, bytes.get(at..)?, depth + 1)?;
            }
            at
        }
        10 => {
            let mut at = 0;
            loop {
                let entry = *bytes.get(at)?;
                at += 1;
                if entry == 0 {
                    break;
                }
                at += 2 + u16_at(at)?;
                at += payload_length(entry, bytes.get(at..)?, depth + 1)?;
            }
            at
        }
        11 => 4 + 4 * i32_at(0)?,
        12 => 4 + 8 * i32_at(0)?,
        _ => return None,
    };
    (length <= bytes.len()).then_some(length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::components::ComponentsRef;

    fn round_trip(patch: &DataComponentPatch) -> DataComponentPatch {
        let mut out = Vec::new();
        write_patch(&mut out, patch);
        let mut reader = Reader::new(&out);
        let back = read_patch(&mut reader, false).unwrap();
        assert_eq!(reader.remaining(), 0);
        back
    }

    #[test]
    fn known_components_round_trip_without_delimiters() {
        let mut enchantments = Enchantments::default();
        enchantments.set("sharpness", 5);
        enchantments.set("unbreaking", 3);
        let mut patch = DataComponentPatch::new();
        patch.set(Component::Damage(12));
        patch.set(Component::CustomName(Text::plain("Hoja")));
        patch.set(Component::Enchantments(enchantments));
        patch.set(Component::RepairCost(3));
        patch.set(Component::Lore(vec![Text::plain("a"), Text::plain("b")]));
        patch.set(Component::DyedColor(0x123456));
        patch.set(Component::PotionContents(PotionContents {
            potion: Some("minecraft:healing".to_owned()),
            custom_color: None,
        }));
        patch.set(Component::Container(vec![
            ItemStack::empty(),
            ItemStack::new(1, 3),
        ]));
        patch.remove(ids::RARITY);
        assert_eq!(round_trip(&patch), patch);
    }

    #[test]
    fn damage_uses_its_26_3_type_id() {
        let mut patch = DataComponentPatch::new();
        patch.set(Component::Damage(7));
        let mut out = Vec::new();
        write_patch(&mut out, &patch);
        assert_eq!(out, vec![1, 0, 3, 7]);
        // Encantamientos: tipo 13, una entrada, toque de seda (34) nivel 1.
        let mut enchantments = Enchantments::default();
        enchantments.set("silk_touch", 1);
        let mut patch = DataComponentPatch::new();
        patch.set(Component::Enchantments(enchantments));
        let mut out = Vec::new();
        write_patch(&mut out, &patch);
        assert_eq!(out, vec![1, 0, 13, 1, 34, 1]);
    }

    #[test]
    fn unknown_delimited_components_are_kept_raw() {
        // Tipo 23 (comida) con tres bytes que no se interpretan, y daño 4 delimitado.
        let bytes = vec![2, 0, 23, 3, 9, 8, 7, 3, 1, 4];
        let mut reader = Reader::new(&bytes);
        let patch = read_patch(&mut reader, true).unwrap();
        assert_eq!(
            patch.get(23),
            Some(&Component::Raw {
                type_id: 23,
                bytes: vec![9, 8, 7]
            })
        );
        assert_eq!(patch.get(ids::DAMAGE), Some(&Component::Damage(4)));
        // Hacia el cliente el crudo sale sin delimitar.
        let mut out = Vec::new();
        write_patch(&mut out, &patch);
        assert_eq!(out, vec![2, 0, 3, 4, 23, 9, 8, 7]);
        let stack = ItemStack {
            count: 1,
            item_id: 5,
            components: ComponentsRef::intern(patch),
        };
        assert!(!stack.components.is_empty());
    }

    #[test]
    fn nbt_lengths_cover_compounds_and_lists() {
        // Compuesto { "text": "hi", "extra": [ ] } (lista vacía de compuestos).
        let mut tag = vec![10, 8, 0, 4];
        tag.extend_from_slice(b"text");
        tag.extend_from_slice(&[0, 2, b'h', b'i', 9, 0, 5]);
        tag.extend_from_slice(b"extra");
        tag.extend_from_slice(&[10, 0, 0, 0, 0, 0]);
        let total = tag.len();
        tag.extend_from_slice(&[0xAA, 0xBB]);
        assert_eq!(nbt_tag_length(&tag, 0), Some(total));
        assert_eq!(nbt_tag_length(&[8, 0, 5, b'a'], 0), None);
    }
}
