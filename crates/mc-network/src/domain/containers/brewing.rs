//! Soporte de pociones (`BrewingStandBlockEntity`): recetas `minecraft:brewing` del
//! data pack, el polvo de blaze como combustible (20 usos) y 400 tics por destilación.

use mc_registry::domain::item_registry::{item_id, item_name};

use super::block_entities::{BlockEntity, BLAZE_POWDER_USES, BREWING_TIME};
use crate::domain::components::{ids, Component};
use crate::domain::crafting::{Recipe, Recipes};
use crate::domain::item_stack::ItemStack;

/// ¿Admite la casilla `slot` del soporte esa pila? (0-2 frascos, 3 ingrediente, 4 combustible).
pub fn accepts(slot: usize, stack: ItemStack) -> bool {
    let name = item_name(stack.item_id).unwrap_or("");
    match slot {
        0..=2 => matches!(
            name,
            "potion" | "splash_potion" | "lingering_potion" | "glass_bottle"
        ),
        3 => super::stations::is_brewing_ingredient(stack),
        _ => name == "blaze_powder",
    }
}

/// Poción base de un frasco (`minecraft:awkward`), si la tiene.
pub fn potion_of(stack: ItemStack) -> Option<String> {
    match stack.component(ids::POTION_CONTENTS) {
        Some(Component::PotionContents(contents)) => contents.potion,
        _ => None,
    }
}

/// Resultado de destilar `input` con `reagent`.
pub fn brew(recipes: &Recipes, input: ItemStack, reagent: ItemStack) -> Option<ItemStack> {
    if input.is_empty() || reagent.is_empty() {
        return None;
    }
    let potion = potion_of(input);
    recipes
        .entries
        .iter()
        .find_map(|entry| match &entry.recipe {
            Recipe::Brewing {
                input: item,
                potions,
                reagent: wanted,
                output,
            } if item.test(input)
                && wanted.test(reagent)
                && potions.as_ref().is_none_or(|potions| {
                    potion
                        .as_ref()
                        .is_some_and(|potion| potions.contains(potion))
                }) =>
            {
                Some(output.create())
            }
            _ => None,
        })
}

fn is_brewable(recipes: &Recipes, entity: &BlockEntity) -> bool {
    let reagent = entity.items[3];
    !reagent.is_empty() && (0..3).any(|slot| brew(recipes, entity.items[slot], reagent).is_some())
}

/// Resultado de un tic del soporte de pociones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BrewingTick {
    pub changed: bool,
    /// Resto del ingrediente (p. ej. frasco vacío del aliento de dragón) si no cupo en la casilla.
    pub dropped: Option<ItemStack>,
}

/// Un tic del soporte. Devuelve si cambió algo.
pub fn tick(entity: &mut BlockEntity, recipes: &Recipes) -> bool {
    tick_with_drops(entity, recipes).changed
}

/// Un tic del soporte devolviendo también los restos que no caben en la casilla del ingrediente.
pub fn tick_with_drops(entity: &mut BlockEntity, recipes: &Recipes) -> BrewingTick {
    let mut out = BrewingTick::default();
    let fuel = entity.items[4];
    if entity.brewing.fuel <= 0
        && item_name(fuel.item_id) == Some("blaze_powder")
        && !fuel.is_empty()
    {
        entity.brewing.fuel = BLAZE_POWDER_USES;
        entity.items[4] = fuel.shrink(1);
        out.changed = true;
    }
    let brewable = is_brewable(recipes, entity);
    let reagent = entity.items[3];
    if entity.brewing.brew_time > 0 {
        entity.brewing.brew_time -= 1;
        if entity.brewing.brew_time == 0 && brewable {
            for bottle in entity.items.iter_mut().take(3) {
                if let Some(result) = brew(recipes, *bottle, reagent) {
                    *bottle = result;
                }
            }
            let remainder = reagent
                .properties()
                .remainder
                .and_then(item_id)
                .map(ItemStack::one);
            let left = reagent.shrink(1);
            entity.items[3] = match (left.is_empty(), remainder) {
                (true, Some(remainder)) => remainder,
                (false, Some(remainder)) => {
                    out.dropped = Some(remainder);
                    left
                }
                _ => left,
            };
        } else if !brewable || reagent.item_id != entity.brewing.ingredient {
            entity.brewing.brew_time = 0;
        }
        out.changed = true;
    } else if brewable && entity.brewing.fuel > 0 {
        entity.brewing.fuel -= 1;
        entity.brewing.brew_time = BREWING_TIME;
        entity.brewing.ingredient = reagent.item_id;
        out.changed = true;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::components::{ComponentsRef, DataComponentPatch, PotionContents};
    use crate::domain::containers::block_entities::ContainerBlock;
    use crate::domain::crafting::{Ingredient, RecipeEntry, Template};

    fn id(name: &str) -> i32 {
        item_id(name).unwrap()
    }

    fn potion(name: &str) -> ItemStack {
        let mut patch = DataComponentPatch::new();
        patch.set(Component::PotionContents(PotionContents {
            potion: Some(format!("minecraft:{name}")),
            custom_color: None,
        }));
        ItemStack {
            count: 1,
            item_id: id("potion"),
            components: ComponentsRef::intern(patch),
        }
    }

    #[test]
    fn nether_wart_makes_an_awkward_potion_in_400_ticks() {
        let awkward = potion("awkward");
        let recipes = Recipes::new(vec![RecipeEntry {
            id: "minecraft:brewing/potion_water_nether_wart".into(),
            group: String::new(),
            category: "misc".into(),
            show_notification: false,
            recipe: Recipe::Brewing {
                input: Ingredient::new(vec![id("potion")]),
                potions: Some(vec!["minecraft:water".into()]),
                reagent: Ingredient::new(vec![id("nether_wart")]),
                output: Template {
                    item_id: awkward.item_id,
                    count: 1,
                    components: awkward.components,
                },
            },
        }]);
        let mut stand = BlockEntity::new(ContainerBlock::Brewing);
        stand.items[0] = potion("water");
        stand.items[2] = potion("water");
        stand.items[3] = ItemStack::one(id("nether_wart"));
        stand.items[4] = ItemStack::one(id("blaze_powder"));
        assert!(tick(&mut stand, &recipes));
        assert_eq!(stand.brewing.brew_time, BREWING_TIME);
        assert_eq!(stand.brewing.fuel, BLAZE_POWDER_USES - 1);
        for _ in 0..BREWING_TIME {
            tick(&mut stand, &recipes);
        }
        assert_eq!(
            potion_of(stand.items[0]).as_deref(),
            Some("minecraft:awkward")
        );
        assert_eq!(
            potion_of(stand.items[2]).as_deref(),
            Some("minecraft:awkward")
        );
        assert!(stand.items[1].is_empty());
        assert!(stand.items[3].is_empty());
    }
}
