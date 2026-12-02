//! Códec de los paquetes de la fase 6 (`domain::progression_packets`). Ids de 26.3
//! sacados del orden de `GameProtocols` de 26.3.

use serde_json::Value;

use crate::domain::progression_packets::{
    AdvancementWire, ProgressionPacket, ProgressionServerbound, RecipeDisplayKind,
    RecipeDisplayWire,
};
use crate::domain::ItemStack;

use super::super::{error::CodecError, item, position, reader::Reader, varint, writer};

pub const OPEN_SCREEN: i32 = 0x3c;
pub const CONTAINER_CLOSE: i32 = 0x11;
pub const CONTAINER_SET_CONTENT: i32 = 0x12;
pub const CONTAINER_SET_DATA: i32 = 0x13;
pub const CONTAINER_SET_SLOT: i32 = 0x14;
pub const SET_EXPERIENCE: i32 = 0x69;
pub const AWARD_STATS: i32 = 0x03;
pub const BLOCK_EVENT: i32 = 0x07;
pub const UPDATE_ADVANCEMENTS: i32 = 0x85;
pub const RECIPE_BOOK_ADD: i32 = 0x4b;
pub const RECIPE_BOOK_SETTINGS: i32 = 0x4d;
pub const UPDATE_RECIPES: i32 = 0x88;
pub const SOUND: i32 = 0x77;

pub const SERVERBOUND_PLACE_RECIPE: i32 = 0x27;
pub const SERVERBOUND_RECIPE_BOOK_CHANGE_SETTINGS: i32 = 0x2f;
pub const SERVERBOUND_RECIPE_BOOK_SEEN_RECIPE: i32 = 0x30;
pub const SERVERBOUND_RENAME_ITEM: i32 = 0x31;
pub const SERVERBOUND_SEEN_ADVANCEMENTS: i32 = 0x33;

/// Ids del registro `slot_display` y `recipe_display` (orden de `SlotDisplays` y `RecipeDisplays`).
const SLOT_EMPTY: i32 = 0;
const SLOT_ANY_FUEL: i32 = 1;
const SLOT_ITEM: i32 = 4;
const SLOT_ITEM_STACK: i32 = 5;
const SLOT_COMPOSITE: i32 = 10;

const TAG_END: u8 = 0;
const TAG_BYTE: u8 = 1;
const TAG_INT: u8 = 3;
const TAG_DOUBLE: u8 = 6;
const TAG_STRING: u8 = 8;
const TAG_LIST: u8 = 9;
const TAG_COMPOUND: u8 = 10;

fn write_nbt_string(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u16).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
}

fn nbt_kind(value: &Value) -> u8 {
    match value {
        Value::Bool(_) => TAG_BYTE,
        Value::Number(number) if number.is_i64() => TAG_INT,
        Value::Number(_) => TAG_DOUBLE,
        Value::String(_) | Value::Null => TAG_STRING,
        Value::Array(_) => TAG_LIST,
        Value::Object(_) => TAG_COMPOUND,
    }
}

fn write_nbt_payload(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Bool(flag) => out.push(u8::from(*flag)),
        Value::Number(number) if number.is_i64() => {
            out.extend_from_slice(&(number.as_i64().unwrap_or(0) as i32).to_be_bytes())
        }
        Value::Number(number) => {
            out.extend_from_slice(&number.as_f64().unwrap_or(0.0).to_be_bytes())
        }
        Value::String(text) => write_nbt_string(out, text),
        Value::Null => write_nbt_string(out, ""),
        Value::Array(values) => {
            // NBT pide listas de un solo tipo: los textos de una lista son compuestos.
            let kind = values.first().map_or(TAG_END, nbt_kind);
            let same = values.iter().all(|value| nbt_kind(value) == kind);
            if same {
                out.push(kind);
                out.extend_from_slice(&(values.len() as i32).to_be_bytes());
                for value in values {
                    write_nbt_payload(out, value);
                }
            } else {
                out.push(TAG_COMPOUND);
                out.extend_from_slice(&(values.len() as i32).to_be_bytes());
                for value in values {
                    match value {
                        Value::Object(_) => write_nbt_payload(out, value),
                        other => {
                            out.push(TAG_STRING);
                            write_nbt_string(out, "text");
                            write_nbt_string(out, other.as_str().unwrap_or(""));
                            out.push(TAG_END);
                        }
                    }
                }
            }
        }
        Value::Object(object) => {
            for (key, value) in object {
                out.push(nbt_kind(value));
                write_nbt_string(out, key);
                write_nbt_payload(out, value);
            }
            out.push(TAG_END);
        }
    }
}

/// Un texto en JSON (`{"translate": ...}` o una cadena) como NBT de red.
pub fn text_nbt(json: &str) -> Vec<u8> {
    let value: Value =
        serde_json::from_str(json).unwrap_or_else(|_| Value::String(json.to_owned()));
    let mut out = vec![nbt_kind(&value)];
    write_nbt_payload(&mut out, &value);
    out
}

/// Un texto traducible (`Component.translatable`).
pub fn translatable_nbt(key: &str) -> Vec<u8> {
    let mut out = vec![TAG_COMPOUND, TAG_STRING];
    write_nbt_string(&mut out, "translate");
    write_nbt_string(&mut out, key);
    out.push(TAG_END);
    out
}

/// `SlotDisplay` de una lista de objetos: vacío, un objeto o compuesto.
fn write_slot(out: &mut Vec<u8>, items: &[i32]) {
    match items {
        [] => varint::write(out, SLOT_EMPTY),
        [single] => {
            varint::write(out, SLOT_ITEM);
            varint::write(out, *single);
        }
        many => {
            varint::write(out, SLOT_COMPOSITE);
            varint::write(out, many.len() as i32);
            for item in many {
                varint::write(out, SLOT_ITEM);
                varint::write(out, *item);
            }
        }
    }
}

/// `SlotDisplay.ItemStackSlotDisplay` (resultado con cantidad y componentes).
fn write_result(out: &mut Vec<u8>, stack: ItemStack) {
    if stack.is_empty() {
        varint::write(out, SLOT_EMPTY);
        return;
    }
    varint::write(out, SLOT_ITEM_STACK);
    varint::write(out, stack.item_id);
    varint::write(out, stack.count);
    super::super::components::write_patch(out, &stack.patch());
}

/// `Ingredient.CONTENTS_STREAM_CODEC`: conjunto directo de objetos (tamaño + 1).
fn write_holder_set(out: &mut Vec<u8>, items: &[i32]) {
    varint::write(out, items.len() as i32 + 1);
    for item in items {
        varint::write(out, *item);
    }
}

fn write_recipe_display(out: &mut Vec<u8>, entry: &RecipeDisplayWire, stations: &Stations) {
    varint::write(out, entry.id);
    match &entry.display {
        RecipeDisplayKind::Shapeless {
            ingredients,
            result,
        } => {
            varint::write(out, 0);
            varint::write(out, ingredients.len() as i32);
            for ingredient in ingredients {
                write_slot(out, ingredient);
            }
            write_result(out, *result);
            write_slot(out, &[stations.crafting_table]);
        }
        RecipeDisplayKind::Shaped {
            width,
            height,
            ingredients,
            result,
        } => {
            varint::write(out, 1);
            varint::write(out, *width);
            varint::write(out, *height);
            varint::write(out, ingredients.len() as i32);
            for ingredient in ingredients {
                write_slot(out, ingredient);
            }
            write_result(out, *result);
            write_slot(out, &[stations.crafting_table]);
        }
        RecipeDisplayKind::Furnace {
            ingredient,
            result,
            duration,
            experience,
        } => {
            varint::write(out, 2);
            write_slot(out, ingredient);
            varint::write(out, SLOT_ANY_FUEL);
            write_result(out, *result);
            write_slot(out, &[stations.furnace]);
            varint::write(out, *duration);
            out.extend_from_slice(&experience.to_be_bytes());
        }
        RecipeDisplayKind::Stonecutter { input, result } => {
            varint::write(out, 3);
            write_slot(out, input);
            write_result(out, *result);
            write_slot(out, &[stations.stonecutter]);
        }
        RecipeDisplayKind::Smithing {
            template,
            base,
            addition,
            result,
        } => {
            varint::write(out, 4);
            write_slot(out, template);
            write_slot(out, base);
            write_slot(out, addition);
            write_result(out, *result);
            write_slot(out, &[stations.smithing_table]);
        }
    }
    // `OPTIONAL_VAR_INT`: 0 vacío, si no valor + 1.
    varint::write(out, entry.group.map_or(0, |group| group + 1));
    varint::write(out, entry.category);
    match &entry.requirements {
        Some(requirements) => {
            out.push(1);
            varint::write(out, requirements.len() as i32);
            for ingredient in requirements {
                write_holder_set(out, ingredient);
            }
        }
        None => out.push(0),
    }
    out.push(u8::from(entry.notification) | (u8::from(entry.highlight) << 1));
}

/// Ids de los bloques-objeto que salen como "estación" en el libro.
struct Stations {
    crafting_table: i32,
    furnace: i32,
    stonecutter: i32,
    smithing_table: i32,
}

fn stations() -> Stations {
    let id = |name: &str| mc_registry::domain::item_registry::item_id(name).unwrap_or(0);
    Stations {
        crafting_table: id("crafting_table"),
        furnace: id("furnace"),
        stonecutter: id("stonecutter"),
        smithing_table: id("smithing_table"),
    }
}

fn write_advancement(out: &mut Vec<u8>, advancement: &AdvancementWire) {
    writer::write_string(out, &advancement.id);
    match &advancement.parent {
        Some(parent) => {
            out.push(1);
            writer::write_string(out, parent);
        }
        None => out.push(0),
    }
    match &advancement.display {
        Some(display) => {
            out.push(1);
            out.extend_from_slice(&text_nbt(&display.title));
            out.extend_from_slice(&text_nbt(&display.description));
            // `ItemStackTemplate`: objeto, cantidad y parche.
            varint::write(out, display.icon.item_id);
            varint::write(out, display.icon.count.max(1));
            super::super::components::write_patch(out, &display.icon.patch());
            varint::write(out, display.frame);
            let mut flags = 0i32;
            if display.background.is_some() {
                flags |= 1;
            }
            if display.show_toast {
                flags |= 2;
            }
            if display.hidden {
                flags |= 4;
            }
            out.extend_from_slice(&flags.to_be_bytes());
            if let Some(background) = &display.background {
                writer::write_string(out, background);
            }
        }
        None => out.push(0),
    }
    varint::write(out, advancement.requirements.len() as i32);
    for group in &advancement.requirements {
        varint::write(out, group.len() as i32);
        for name in group {
            writer::write_string(out, name);
        }
    }
    out.push(u8::from(advancement.sends_telemetry));
    if let Some(display) = &advancement.display {
        out.extend_from_slice(&display.x.to_be_bytes());
        out.extend_from_slice(&display.y.to_be_bytes());
    } else {
        out.extend_from_slice(&0f32.to_be_bytes());
        out.extend_from_slice(&0f32.to_be_bytes());
    }
}

pub fn encode(out: &mut Vec<u8>, packet: &ProgressionPacket) {
    match packet {
        ProgressionPacket::OpenScreen {
            container_id,
            menu_type,
            title,
        } => {
            varint::write(out, OPEN_SCREEN);
            varint::write(out, *container_id);
            varint::write(out, *menu_type);
            out.extend_from_slice(&translatable_nbt(title));
        }
        ProgressionPacket::ContainerClose { container_id } => {
            varint::write(out, CONTAINER_CLOSE);
            varint::write(out, *container_id);
        }
        ProgressionPacket::ContainerContent {
            container_id,
            state_id,
            slots,
            carried,
        } => {
            varint::write(out, CONTAINER_SET_CONTENT);
            varint::write(out, *container_id);
            varint::write(out, *state_id);
            varint::write(out, slots.len() as i32);
            for stack in slots {
                item::write(out, *stack);
            }
            item::write(out, *carried);
        }
        ProgressionPacket::ContainerSlot {
            container_id,
            state_id,
            slot,
            item: stack,
        } => {
            varint::write(out, CONTAINER_SET_SLOT);
            varint::write(out, *container_id);
            varint::write(out, *state_id);
            out.extend_from_slice(&slot.to_be_bytes());
            item::write(out, *stack);
        }
        ProgressionPacket::ContainerData {
            container_id,
            property,
            value,
        } => {
            varint::write(out, CONTAINER_SET_DATA);
            varint::write(out, *container_id);
            out.extend_from_slice(&property.to_be_bytes());
            out.extend_from_slice(&value.to_be_bytes());
        }
        ProgressionPacket::SetExperience {
            progress,
            level,
            total,
        } => {
            varint::write(out, SET_EXPERIENCE);
            out.extend_from_slice(&progress.to_be_bytes());
            varint::write(out, *level);
            varint::write(out, *total);
        }
        ProgressionPacket::AwardStats(stats) => {
            varint::write(out, AWARD_STATS);
            varint::write(out, stats.len() as i32);
            for (kind, id, value) in stats {
                varint::write(out, *kind);
                varint::write(out, *id);
                varint::write(out, *value);
            }
        }
        ProgressionPacket::BlockEvent {
            position: at,
            action,
            param,
            block,
        } => {
            varint::write(out, BLOCK_EVENT);
            out.extend_from_slice(&position::pack(*at).to_be_bytes());
            out.push(*action);
            out.push(*param);
            varint::write(out, *block);
        }
        ProgressionPacket::UpdateAdvancements {
            reset,
            added,
            removed,
            progress,
            show,
        } => {
            varint::write(out, UPDATE_ADVANCEMENTS);
            out.push(u8::from(*reset));
            varint::write(out, added.len() as i32);
            for advancement in added {
                write_advancement(out, advancement);
            }
            varint::write(out, removed.len() as i32);
            for id in removed {
                writer::write_string(out, id);
            }
            varint::write(out, progress.len() as i32);
            for (id, criteria) in progress {
                writer::write_string(out, id);
                varint::write(out, criteria.len() as i32);
                for (name, done) in criteria {
                    writer::write_string(out, name);
                    // `CriterionProgress`: instante opcional en milisegundos.
                    match done {
                        Some(at) => {
                            out.push(1);
                            out.extend_from_slice(&at.to_be_bytes());
                        }
                        None => out.push(0),
                    }
                }
            }
            out.push(u8::from(*show));
        }
        ProgressionPacket::RecipeBookAdd { entries, replace } => {
            let stations = stations();
            varint::write(out, RECIPE_BOOK_ADD);
            varint::write(out, entries.len() as i32);
            for entry in entries {
                write_recipe_display(out, entry, &stations);
            }
            out.push(u8::from(*replace));
        }
        ProgressionPacket::RecipeBookSettings(settings) => {
            varint::write(out, RECIPE_BOOK_SETTINGS);
            for (open, filtering) in settings {
                out.push(u8::from(*open));
                out.push(u8::from(*filtering));
            }
        }
        ProgressionPacket::UpdateRecipes {
            property_sets,
            stonecutter,
        } => {
            varint::write(out, UPDATE_RECIPES);
            varint::write(out, property_sets.len() as i32);
            for (key, items) in property_sets {
                writer::write_string(out, key);
                varint::write(out, items.len() as i32);
                for item in items {
                    varint::write(out, *item);
                }
            }
            varint::write(out, stonecutter.len() as i32);
            for (input, result) in stonecutter {
                write_holder_set(out, input);
                write_result(out, *result);
            }
        }
        ProgressionPacket::Sound {
            sound_id,
            category,
            x,
            y,
            z,
            volume,
            pitch,
            seed,
        } => {
            varint::write(out, SOUND);
            // `Holder<SoundEvent>` por registro: id + 1.
            varint::write(out, sound_id + 1);
            varint::write(out, *category);
            out.extend_from_slice(&((x * 8.0) as i32).to_be_bytes());
            out.extend_from_slice(&((y * 8.0) as i32).to_be_bytes());
            out.extend_from_slice(&((z * 8.0) as i32).to_be_bytes());
            out.extend_from_slice(&volume.to_be_bytes());
            out.extend_from_slice(&pitch.to_be_bytes());
            out.extend_from_slice(&seed.to_be_bytes());
        }
    }
}

/// Paquetes del cliente de la fase 6. `None` si el id no es de los suyos.
pub fn decode(
    id: i32,
    reader: &mut Reader<'_>,
) -> Result<Option<ProgressionServerbound>, CodecError> {
    Ok(Some(match id {
        SERVERBOUND_RENAME_ITEM => ProgressionServerbound::RenameItem {
            name: reader.read_string(32767)?,
        },
        SERVERBOUND_SEEN_ADVANCEMENTS => {
            let action = reader.read_varint()?;
            let tab = if action == 0 {
                Some(reader.read_string(32767)?)
            } else {
                None
            };
            ProgressionServerbound::SeenAdvancements {
                opened: action == 0,
                tab,
            }
        }
        SERVERBOUND_RECIPE_BOOK_CHANGE_SETTINGS => {
            ProgressionServerbound::RecipeBookChangeSettings {
                book: reader.read_varint()?,
                open: reader.read_bool()?,
                filtering: reader.read_bool()?,
            }
        }
        SERVERBOUND_RECIPE_BOOK_SEEN_RECIPE => ProgressionServerbound::RecipeBookSeenRecipe {
            recipe: reader.read_varint()?,
        },
        SERVERBOUND_PLACE_RECIPE => ProgressionServerbound::PlaceRecipe {
            container_id: reader.read_varint()?,
            recipe: reader.read_varint()?,
            use_max: reader.read_bool()?,
        },
        _ => return Ok(None),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::BlockCoord;

    #[test]
    fn container_packets_use_the_26_3_layout() {
        let mut out = Vec::new();
        encode(
            &mut out,
            &ProgressionPacket::ContainerData {
                container_id: 3,
                property: 2,
                value: 100,
            },
        );
        assert_eq!(out, vec![0x13, 3, 0, 2, 0, 100]);
        let mut out = Vec::new();
        encode(
            &mut out,
            &ProgressionPacket::OpenScreen {
                container_id: 1,
                menu_type: 2,
                title: "container.chest".into(),
            },
        );
        assert_eq!(&out[..3], &[0x3c, 1, 2]);
        assert_eq!(out[3], TAG_COMPOUND);
        let mut out = Vec::new();
        encode(
            &mut out,
            &ProgressionPacket::BlockEvent {
                position: BlockCoord::new(0, 64, 0),
                action: 1,
                param: 1,
                block: 200,
            },
        );
        assert_eq!(out[0], 0x07);
        assert_eq!(&out[9..], &[1, 1, 0xc8, 0x01]);
    }

    #[test]
    fn json_text_becomes_a_compound() {
        let nbt = text_nbt(r#"{"translate":"advancements.story.root.title"}"#);
        assert_eq!(nbt[0], TAG_COMPOUND);
        assert_eq!(nbt[1], TAG_STRING);
        assert_eq!(*nbt.last().unwrap(), TAG_END);
        assert_eq!(text_nbt("\"hola\"")[0], TAG_STRING);
    }

    #[test]
    fn rename_and_seen_advancements_decode() {
        let mut reader = Reader::new(&[3, b'a', b'b', b'c']);
        assert_eq!(
            decode(SERVERBOUND_RENAME_ITEM, &mut reader).unwrap(),
            Some(ProgressionServerbound::RenameItem { name: "abc".into() })
        );
        let mut reader = Reader::new(&[1]);
        assert_eq!(
            decode(SERVERBOUND_SEEN_ADVANCEMENTS, &mut reader).unwrap(),
            Some(ProgressionServerbound::SeenAdvancements {
                opened: false,
                tab: None
            })
        );
    }
}
