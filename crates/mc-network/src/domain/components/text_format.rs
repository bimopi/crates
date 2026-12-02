//! Formato de texto de los componentes, para guardarlos en `players.txt` y en las
//! entidades de bloque. Sin espacios ni comas, así cabe en un campo de esos archivos.
//!
//! `damage=5;enchantments=minecraft:sharpness:3+minecraft:unbreaking:2;custom_name=0800034869`
//!
//! Los encantamientos y las pociones van por nombre, no por id de red: el archivo no
//! depende del orden del registro. Los textos van en hexadecimal (su NBT de red), y lo
//! que el servidor no interpreta va como `raw.<tipo>=<hex>`. Un campo que no se
//! entiende se ignora: un archivo de una versión futura no tumba la carga.

use super::{
    ids, Component, ComponentsRef, DataComponentPatch, Enchantments, PatchEntry, PotionContents,
    Text,
};
use crate::domain::item_stack::ItemStack;

pub fn encode(patch: &DataComponentPatch) -> String {
    let mut fields = Vec::new();
    for entry in patch.entries() {
        match entry {
            PatchEntry::Removed(type_id) => fields.push(format!("!{type_id}")),
            PatchEntry::Set(component) => fields.push(encode_component(component)),
        }
    }
    fields.join(";")
}

fn encode_enchantments(enchantments: &Enchantments) -> String {
    enchantments
        .0
        .iter()
        .map(|(name, level)| format!("{name}:{level}"))
        .collect::<Vec<_>>()
        .join("+")
}

fn encode_component(component: &Component) -> String {
    match component {
        Component::MaxStackSize(value) => format!("max_stack_size={value}"),
        Component::MaxDamage(value) => format!("max_damage={value}"),
        Component::Damage(value) => format!("damage={value}"),
        Component::Unbreakable => "unbreakable".to_owned(),
        Component::CustomName(text) => format!("custom_name={}", hex(&text.0)),
        Component::ItemName(text) => format!("item_name={}", hex(&text.0)),
        Component::Lore(lines) => format!(
            "lore={}",
            lines
                .iter()
                .map(|line| hex(&line.0))
                .collect::<Vec<_>>()
                .join("+")
        ),
        Component::Rarity(value) => format!("rarity={value}"),
        Component::Enchantments(enchantments) => {
            format!("enchantments={}", encode_enchantments(enchantments))
        }
        Component::RepairCost(value) => format!("repair_cost={value}"),
        Component::EnchantmentGlintOverride(value) => format!("glint={}", u8::from(*value)),
        Component::StoredEnchantments(enchantments) => {
            format!("stored_enchantments={}", encode_enchantments(enchantments))
        }
        Component::DyedColor(value) => format!("dyed_color={value}"),
        Component::PotionContents(contents) => format!(
            "potion={}+{}",
            contents.potion.as_deref().unwrap_or(""),
            contents
                .custom_color
                .map(|color| color.to_string())
                .unwrap_or_default()
        ),
        Component::Container(items) => format!("container={}", hex(encode_items(items).as_bytes())),
        Component::Raw { type_id, bytes } => format!("raw.{type_id}={}", hex(bytes)),
    }
}

/// Casillas como `casilla/objeto/cantidad/componentes` separadas por `|`.
pub fn encode_items(items: &[ItemStack]) -> String {
    items
        .iter()
        .enumerate()
        .filter(|(_, stack)| !stack.is_empty())
        .map(|(slot, stack)| {
            format!(
                "{slot}/{}/{}/{}",
                stack.item_id,
                stack.count,
                encode(&stack.patch())
            )
        })
        .collect::<Vec<_>>()
        .join("|")
}

pub fn decode_items(text: &str) -> Vec<ItemStack> {
    let mut items = Vec::new();
    for entry in text.split('|').filter(|entry| !entry.is_empty()) {
        let mut parts = entry.splitn(4, '/');
        let (Some(slot), Some(item), Some(count)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (Ok(slot), Ok(item_id), Ok(count)) = (
            slot.parse::<usize>(),
            item.parse::<i32>(),
            count.parse::<i32>(),
        ) else {
            continue;
        };
        if slot >= 256 || count <= 0 {
            continue;
        }
        if items.len() <= slot {
            items.resize(slot + 1, ItemStack::empty());
        }
        let components = ComponentsRef::intern(decode(parts.next().unwrap_or("")));
        items[slot] = ItemStack {
            count,
            item_id,
            components,
        };
    }
    items
}

pub fn decode(text: &str) -> DataComponentPatch {
    let mut patch = DataComponentPatch::new();
    for field in text.split(';').filter(|field| !field.is_empty()) {
        if let Some(type_id) = field.strip_prefix('!') {
            if let Ok(type_id) = type_id.parse::<i32>() {
                if (0..ids::COUNT).contains(&type_id) {
                    patch.remove(type_id);
                }
            }
            continue;
        }
        if let Some(component) = decode_component(field) {
            patch.set(component);
        }
    }
    patch
}

fn decode_enchantments(value: &str) -> Enchantments {
    let mut enchantments = Enchantments::default();
    for entry in value.split('+').filter(|entry| !entry.is_empty()) {
        if let Some((name, level)) = entry.rsplit_once(':') {
            if let Ok(level) = level.parse::<i32>() {
                enchantments.set(name, level);
            }
        }
    }
    enchantments
}

fn decode_component(field: &str) -> Option<Component> {
    let (key, value) = field.split_once('=').unwrap_or((field, ""));
    let int = || value.parse::<i32>().ok();
    let component = match key {
        "max_stack_size" => Component::MaxStackSize(int()?),
        "max_damage" => Component::MaxDamage(int()?),
        "damage" => Component::Damage(int()?),
        "unbreakable" => Component::Unbreakable,
        "custom_name" => Component::CustomName(Text(unhex(value)?)),
        "item_name" => Component::ItemName(Text(unhex(value)?)),
        "lore" => Component::Lore(
            value
                .split('+')
                .filter(|line| !line.is_empty())
                .map(|line| unhex(line).map(Text))
                .collect::<Option<Vec<_>>>()?,
        ),
        "rarity" => Component::Rarity(int()?),
        "enchantments" => Component::Enchantments(decode_enchantments(value)),
        "stored_enchantments" => Component::StoredEnchantments(decode_enchantments(value)),
        "repair_cost" => Component::RepairCost(int()?),
        "glint" => Component::EnchantmentGlintOverride(value == "1"),
        "dyed_color" => Component::DyedColor(int()?),
        "potion" => {
            let (potion, color) = value.split_once('+').unwrap_or((value, ""));
            Component::PotionContents(PotionContents {
                potion: (!potion.is_empty()).then(|| potion.to_owned()),
                custom_color: color.parse().ok(),
            })
        }
        "container" => {
            let text = String::from_utf8(unhex(value)?).ok()?;
            Component::Container(decode_items(&text))
        }
        _ => {
            let type_id = key.strip_prefix("raw.")?.parse::<i32>().ok()?;
            if !(0..ids::COUNT).contains(&type_id) {
                return None;
            }
            Component::Raw {
                type_id,
                bytes: unhex(value)?,
            }
        }
    };
    Some(component)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_component_round_trips_through_text() {
        let mut enchantments = Enchantments::default();
        enchantments.set("sharpness", 3);
        enchantments.set("unbreaking", 2);
        let inner = ItemStack::new(1, 5).with_damage(0);
        let mut patch = DataComponentPatch::new();
        patch.set(Component::Damage(5));
        patch.set(Component::Unbreakable);
        patch.set(Component::CustomName(Text::plain("Mi espada")));
        patch.set(Component::Lore(vec![Text::plain("x"), Text::plain("y")]));
        patch.set(Component::Enchantments(enchantments.clone()));
        patch.set(Component::StoredEnchantments(enchantments));
        patch.set(Component::RepairCost(7));
        patch.set(Component::EnchantmentGlintOverride(true));
        patch.set(Component::DyedColor(-6265536));
        patch.set(Component::PotionContents(PotionContents {
            potion: Some("minecraft:swiftness".to_owned()),
            custom_color: Some(5),
        }));
        patch.set(Component::Container(vec![ItemStack::empty(), inner]));
        patch.set(Component::Raw {
            type_id: 23,
            bytes: vec![1, 2, 3],
        });
        patch.remove(ids::RARITY);
        let text = encode(&patch);
        assert!(!text.contains(' ') && !text.contains(','), "{text}");
        assert_eq!(decode(&text), patch);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let patch = decode("damage=3;futuro=1;raw.999=00;damage_x");
        assert_eq!(patch.get(ids::DAMAGE), Some(&Component::Damage(3)));
        assert_eq!(patch.entries().len(), 1);
    }
}
