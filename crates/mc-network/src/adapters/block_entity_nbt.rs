//! Entidades de bloque (cofres, hornos, soportes de pociones...) como entradas de
//! `block_entities` de un chunk de Java 26.3.
//!
//! Los nombres de campo vienen del código de referencia (`AbstractFurnaceBlockEntity`,
//! `BrewingStandBlockEntity`, `HopperBlockEntity`, `RandomizableContainerBlockEntity`).
//! Lo que Java no tiene se guarda en claves `crate_*`, que Java ignora:
//! `crate_items` es el estado exacto de los objetos, `crate_stored_xp` la experiencia
//! guardada del horno y `crate_brew_ingredient` el ingrediente de la destilación.

use std::io;

use super::nbt_file::Tag;
use crate::domain::components::text_format;
use crate::domain::containers::block_entities::{
    BlockEntity, ContainerBlock, BLAZE_POWDER_USES, BREWING_TIME,
};
use crate::domain::crafting::CookingKind;
use crate::domain::item_stack::ItemStack;
use crate::domain::BlockCoord;
use mc_registry::domain::item_registry;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn java_id(kind: ContainerBlock) -> &'static str {
    match kind {
        ContainerBlock::Chest => "minecraft:chest",
        ContainerBlock::TrappedChest => "minecraft:trapped_chest",
        ContainerBlock::Barrel => "minecraft:barrel",
        ContainerBlock::ShulkerBox => "minecraft:shulker_box",
        ContainerBlock::Furnace(CookingKind::Smelting) => "minecraft:furnace",
        ContainerBlock::Furnace(CookingKind::Blasting) => "minecraft:blast_furnace",
        ContainerBlock::Furnace(CookingKind::Smoking) => "minecraft:smoker",
        ContainerBlock::Furnace(CookingKind::Campfire) => "minecraft:campfire",
        ContainerBlock::Hopper => "minecraft:hopper",
        ContainerBlock::Dispenser => "minecraft:dispenser",
        ContainerBlock::Dropper => "minecraft:dropper",
        ContainerBlock::Brewing => "minecraft:brewing_stand",
    }
}

/// `block_entities` de un chunk: la entidad de `position` en formato de Java.
pub fn to_tag(position: BlockCoord, entity: &BlockEntity) -> io::Result<Tag> {
    let mut items = Vec::new();
    for (slot, stack) in entity.items.iter().enumerate() {
        if stack.is_empty() {
            continue;
        }
        let name = item_registry::item_name(stack.item_id)
            .ok_or_else(|| invalid(format!("objeto {} sin nombre", stack.item_id)))?;
        items.push(Tag::Compound(vec![
            ("Slot".into(), Tag::Byte(slot as i8)),
            ("id".into(), Tag::String(format!("minecraft:{name}"))),
            ("count".into(), Tag::Int(stack.count)),
        ]));
    }
    let mut entries = vec![
        ("id".into(), Tag::String(java_id(entity.kind).into())),
        ("x".into(), Tag::Int(position.x)),
        ("y".into(), Tag::Int(position.y)),
        ("z".into(), Tag::Int(position.z)),
        ("Items".into(), Tag::List(items)),
        (
            "crate_items".into(),
            Tag::String(text_format::encode_items(&entity.items)),
        ),
    ];
    match entity.kind {
        ContainerBlock::Furnace(_) => {
            let state = entity.furnace;
            entries.extend([
                ("lit_time_remaining".into(), Tag::Int(state.lit_time)),
                ("lit_total_time".into(), Tag::Int(state.lit_duration)),
                (
                    "cooking_time_spent".into(),
                    Tag::Int(state.cooking_progress),
                ),
                ("cooking_total_time".into(), Tag::Int(state.cooking_total)),
                ("speed_multiplier".into(), Tag::Float(1.0)),
                ("crate_stored_xp".into(), Tag::Float(state.stored_xp)),
            ]);
        }
        ContainerBlock::Brewing => {
            let state = entity.brewing;
            entries.extend([
                ("BrewTime".into(), Tag::Int(state.brew_time)),
                ("total_brew_time".into(), Tag::Int(BREWING_TIME)),
                ("Fuel".into(), Tag::Int(state.fuel)),
                ("total_fuel".into(), Tag::Int(BLAZE_POWDER_USES)),
                ("speed_multiplier".into(), Tag::Float(1.0)),
                ("crate_brew_ingredient".into(), Tag::Int(state.ingredient)),
            ]);
        }
        ContainerBlock::Hopper => {
            entries.push(("TransferCooldown".into(), Tag::Int(entity.hopper_cooldown)));
        }
        _ => {}
    }
    if let Some((table, seed)) = &entity.loot_table {
        entries.push(("LootTable".into(), Tag::String(table.clone())));
        entries.push(("LootTableSeed".into(), Tag::Long(*seed)));
    }
    Ok(Tag::Compound(entries))
}

fn int(tag: &Tag, key: &str) -> Option<i32> {
    tag.get(key).and_then(Tag::as_int)
}

/// Lee una entrada de `block_entities`. `None` si es de un tipo que Crate no gestiona
/// (carteles, cabezas...): esas no se tocan.
pub fn from_tag(tag: &Tag) -> io::Result<Option<(BlockCoord, BlockEntity)>> {
    let id = tag
        .get("id")
        .and_then(Tag::as_str)
        .ok_or_else(|| invalid("entidad sin id"))?;
    let Some(kind) = ContainerBlock::for_block(id.strip_prefix("minecraft:").unwrap_or(id)) else {
        return Ok(None);
    };
    let position = BlockCoord::new(
        int(tag, "x").ok_or_else(|| invalid("x"))?,
        int(tag, "y").ok_or_else(|| invalid("y"))?,
        int(tag, "z").ok_or_else(|| invalid("z"))?,
    );
    let mut entity = BlockEntity::new(kind);
    if let Some(text) = tag.get("crate_items").and_then(Tag::as_str) {
        for (slot, stack) in text_format::decode_items(text)
            .into_iter()
            .enumerate()
            .take(entity.items.len())
        {
            entity.items[slot] = stack;
        }
    } else if let Some(items) = tag.get("Items").and_then(Tag::as_list) {
        for item in items {
            let slot = item
                .get("Slot")
                .and_then(Tag::as_int)
                .ok_or_else(|| invalid("Slot"))?;
            let name = item
                .get("id")
                .and_then(Tag::as_str)
                .ok_or_else(|| invalid("id de objeto"))?;
            let bare = name.strip_prefix("minecraft:").unwrap_or(name);
            let item_id = item_registry::item_id(bare)
                .ok_or_else(|| invalid(format!("objeto desconocido {name}")))?;
            let count = int(item, "count").ok_or_else(|| invalid("count"))?;
            let slot = usize::try_from(slot).map_err(|_| invalid("casilla negativa"))?;
            if slot < entity.items.len() {
                entity.items[slot] = ItemStack::one(item_id).with_count(count);
            }
        }
    }
    if let ContainerBlock::Furnace(_) = kind {
        entity.furnace.lit_time = int(tag, "lit_time_remaining").unwrap_or(0);
        entity.furnace.lit_duration = int(tag, "lit_total_time").unwrap_or(0);
        entity.furnace.cooking_progress = int(tag, "cooking_time_spent").unwrap_or(0);
        entity.furnace.cooking_total = int(tag, "cooking_total_time").unwrap_or(0);
        entity.furnace.stored_xp = tag
            .get("crate_stored_xp")
            .and_then(Tag::as_float)
            .unwrap_or(0.0);
    }
    if kind == ContainerBlock::Brewing {
        entity.brewing.brew_time = int(tag, "BrewTime").unwrap_or(0);
        entity.brewing.fuel = int(tag, "Fuel").unwrap_or(0);
        entity.brewing.ingredient = int(tag, "crate_brew_ingredient").unwrap_or(0);
    }
    if kind == ContainerBlock::Hopper {
        entity.hopper_cooldown = int(tag, "TransferCooldown").unwrap_or(0);
    }
    if let Some(table) = tag.get("LootTable").and_then(Tag::as_str) {
        let seed = tag.get("LootTableSeed").and_then(Tag::as_long).unwrap_or(0);
        entity.loot_table = Some((table.to_owned(), seed));
    }
    Ok(Some((position, entity)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chest_furnace_and_brewing_stand_survive_a_round_trip() -> io::Result<()> {
        let mut chest = BlockEntity::new(ContainerBlock::Chest);
        chest.items[3] =
            ItemStack::one(item_registry::item_id("stone").unwrap_or(1)).with_count(12);
        chest.loot_table = Some(("minecraft:chests/simple_dungeon".into(), 42));
        let mut furnace = BlockEntity::new(ContainerBlock::Furnace(CookingKind::Smelting));
        furnace.furnace.lit_time = 300;
        furnace.furnace.stored_xp = 1.5;
        let mut brewing = BlockEntity::new(ContainerBlock::Brewing);
        brewing.brewing.brew_time = 120;
        brewing.brewing.fuel = 7;
        for (position, entity) in [
            (BlockCoord::new(1, 64, -2), chest),
            (BlockCoord::new(3, 64, 3), furnace),
            (BlockCoord::new(-4, 70, 9), brewing),
        ] {
            let tag = to_tag(position, &entity)?;
            assert_eq!(from_tag(&tag)?, Some((position, entity)));
        }
        Ok(())
    }

    #[test]
    fn a_sign_is_not_a_crate_block_entity() -> io::Result<()> {
        let tag = Tag::Compound(vec![
            ("id".into(), Tag::String("minecraft:oak_sign".into())),
            ("x".into(), Tag::Int(0)),
            ("y".into(), Tag::Int(64)),
            ("z".into(), Tag::Int(0)),
        ]);
        assert_eq!(from_tag(&tag)?, None);
        Ok(())
    }
}
