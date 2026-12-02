
impl Recipes {
    pub fn new(entries: Vec<RecipeEntry>) -> Self {
        Self {
            entries,
            item_tags: std::collections::HashMap::new(),
        }
    }

    /// ¿Está el objeto en el tag (`minecraft:diamond_tool_materials`)?
    pub fn item_in_tag(&self, tag: &str, item_id: i32) -> bool {
        self.item_tags
            .get(&super::components::full_name(tag))
            .is_some_and(|items| items.binary_search(&item_id).is_ok())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.id == id)
    }

    /// `RecipeManager.getRecipeFor(CRAFTING)`: la primera receta de fabricación que
    /// encaja y da algo.
    pub fn find_crafting(&self, grid_width: usize, grid: &[ItemStack]) -> Option<CraftMatch> {
        let input = CraftingInput::of(grid_width, grid);
        if input.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.recipe.is_crafting())
            .find_map(|(index, entry)| {
                assemble(&entry.recipe, &input)
                    .filter(|result| !result.is_empty())
                    .map(|result| CraftMatch { index, result })
            })
    }

    /// Receta de cocina para `input` en ese tipo de horno.
    pub fn find_cooking(
        &self,
        kind: CookingKind,
        input: ItemStack,
    ) -> Option<(usize, ItemStack, f32, i32)> {
        self.entries
            .iter()
            .enumerate()
            .find_map(|(index, entry)| match &entry.recipe {
                Recipe::Cooking {
                    kind: recipe_kind,
                    ingredient,
                    result,
                    experience,
                    time,
                } if *recipe_kind == kind && ingredient.test(input) => {
                    Some((index, result.create(), *experience, *time))
                }
                _ => None,
            })
    }

    /// ¿Hay alguna receta de cocina de ese horno que acepte el objeto?
    pub fn is_cookable(&self, kind: CookingKind, input: ItemStack) -> bool {
        self.find_cooking(kind, input).is_some()
    }

    /// Recetas del cortapiedras para la entrada, en el orden del data pack.
    pub fn stonecutting(&self, input: ItemStack) -> Vec<(usize, ItemStack)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| match &entry.recipe {
                Recipe::Stonecutting { ingredient, result } if ingredient.test(input) => {
                    Some((index, result.create()))
                }
                _ => None,
            })
            .collect()
    }

    /// Resultado de la mesa de herrería para plantilla, base y material.
    pub fn smithing(
        &self,
        template: ItemStack,
        base: ItemStack,
        addition: ItemStack,
    ) -> Option<(usize, ItemStack)> {
        self.entries.iter().enumerate().find_map(|(index, entry)| {
            let result = match &entry.recipe {
                Recipe::SmithingTransform {
                    template: t,
                    base: b,
                    addition: a,
                    result,
                } if t.test(template) && b.test(base) && a.test(addition) => {
                    Some(result.with_components_of(base, 0).with_count(result.count))
                }
                Recipe::SmithingTrim {
                    template: t,
                    base: b,
                    addition: a,
                    pattern,
                } if t.test(template) && b.test(base) && a.test(addition) => {
                    special::apply_trim(base, addition, pattern)
                }
                _ => None,
            }?;
            Some((index, result))
        })
    }

    /// ¿Vale el objeto para alguna casilla de la herrería? (0 plantilla, 1 base, 2 material).
    pub fn smithing_accepts(&self, slot: usize, stack: ItemStack) -> bool {
        self.entries.iter().any(|entry| match &entry.recipe {
            Recipe::SmithingTransform {
                template,
                base,
                addition,
                ..
            }
            | Recipe::SmithingTrim {
                template,
                base,
                addition,
                ..
            } => [template, base, addition][slot.min(2)].test(stack),
            _ => false,
        })
    }
}

/// Monta el resultado de una receta de fabricación, o `None` si no encaja.
pub fn assemble(recipe: &Recipe, input: &CraftingInput) -> Option<ItemStack> {
    match recipe {
        Recipe::Shaped {
            width,
            height,
            cells,
            result,
        } => {
            if input.width != *width || input.height != *height {
                return None;
            }
            let matches = |mirrored: bool| {
                (0..*height).all(|y| {
                    (0..*width).all(|x| {
                        let px = if mirrored { width - 1 - x } else { x };
                        let stack = input.get(x, y);
                        match &cells[y * width + px] {
                            Some(ingredient) => ingredient.test(stack),
                            None => stack.is_empty(),
                        }
                    })
                })
            };
            (matches(false) || matches(true)).then(|| result.create())
        }
        Recipe::Shapeless {
            ingredients,
            result,
        } => {
            let stacks: Vec<ItemStack> = input.stacks().collect();
            (stacks.len() == ingredients.len() && shapeless_match(ingredients, &stacks))
                .then(|| result.create())
        }
        Recipe::Transmute {
            input: input_ingredient,
            material,
            min_materials,
            max_materials,
            add_material_count,
            result,
        } => {
            let count = input.ingredient_count() as i32;
            if count < min_materials + 1 || count > max_materials + 1 {
                return None;
            }
            let mut found = None;
            let mut materials = 0;
            for stack in input.stacks() {
                if input_ingredient.test(stack) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(stack);
                } else if material.test(stack) {
                    materials += 1;
                } else {
                    return None;
                }
            }
            let found = found?;
            if materials < *min_materials || materials > *max_materials {
                return None;
            }
            let extra = if *add_material_count { materials } else { 0 };
            let made = result.with_components_of(found, extra);
            // Como vanilla: no vale una "transformación" que deja el objeto igual.
            if made.count == 1 && made.same_item_components(found) {
                return None;
            }
            Some(made)
        }
        Recipe::Dye {
            target,
            dye,
            result,
        } => special::dye(target, dye, *result, input),
        Recipe::Imbue {
            source,
            material,
            result,
        } => {
            if input.width != 3 || input.height != 3 || input.ingredient_count() != 9 {
                return None;
            }
            for y in 0..3 {
                for x in 0..3 {
                    let ingredient = if x == 1 && y == 1 { source } else { material };
                    if !ingredient.test(input.get(x, y)) {
                        return None;
                    }
                }
            }
            let potion = input.get(1, 1).component(ids::POTION_CONTENTS);
            let made = result.create();
            Some(match potion {
                Some(component) => made.edit(|patch| patch.set(component)),
                None => made,
            })
        }
        Recipe::RepairItem => special::repair(input),
        Recipe::DecoratedPot { sides, result } => special::decorated_pot(sides, *result, input),
        Recipe::FireworkRocket {
            shell,
            fuel,
            star,
            result,
        } => special::firework_rocket(shell, fuel, star, *result, input),
        _ => None,
    }
}

/// Reparto de los objetos entre los ingredientes de una receta sin forma: cada objeto
/// va a un ingrediente distinto (emparejamiento bipartito con vuelta atrás).
fn shapeless_match(ingredients: &[Ingredient], stacks: &[ItemStack]) -> bool {
    fn assign(
        ingredient: usize,
        ingredients: &[Ingredient],
        stacks: &[ItemStack],
        used: &mut [bool],
    ) -> bool {
        if ingredient == ingredients.len() {
            return true;
        }
        for (index, stack) in stacks.iter().enumerate() {
            if !used[index] && ingredients[ingredient].test(*stack) {
                used[index] = true;
                if assign(ingredient + 1, ingredients, stacks, used) {
                    return true;
                }
                used[index] = false;
            }
        }
        false
    }
    let mut used = vec![false; stacks.len()];
    assign(0, ingredients, stacks, &mut used)
}

/// Lo que queda en cada casilla de la rejilla (en orden de rejilla) tras fabricar
/// una vez: el resto del objeto (cubo de la leche → cubo) o nada.
pub fn remaining_items(grid: &[ItemStack]) -> Vec<ItemStack> {
    grid.iter()
        .map(|stack| {
            if stack.is_empty() {
                return ItemStack::empty();
            }
            stack
                .properties()
                .remainder
                .and_then(mc_registry::domain::item_registry::item_id)
                .map(ItemStack::one)
                .unwrap_or_else(ItemStack::empty)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STICK: i32 = 10;
    const PLANKS: i32 = 20;
    const COAL: i32 = 30;
    const TORCH: i32 = 40;

    fn template(item_id: i32, count: i32) -> Template {
        Template {
            item_id,
            count,
            components: ComponentsRef::EMPTY,
        }
    }

    fn recipes() -> Recipes {
        Recipes::new(vec![
            RecipeEntry {
                id: "minecraft:torch".into(),
                group: String::new(),
                category: "misc".into(),
                show_notification: true,
                recipe: Recipe::Shaped {
                    width: 1,
                    height: 2,
                    cells: vec![
                        Some(Ingredient::new(vec![COAL])),
                        Some(Ingredient::new(vec![STICK])),
                    ],
                    result: template(TORCH, 4),
                },
            },
            RecipeEntry {
                id: "minecraft:stick".into(),
                group: String::new(),
                category: "misc".into(),
                show_notification: true,
                recipe: Recipe::Shapeless {
                    ingredients: vec![Ingredient::new(vec![PLANKS]), Ingredient::new(vec![PLANKS])],
                    result: template(STICK, 4),
                },
            },
        ])
    }

    #[test]
    fn a_shaped_recipe_matches_anywhere_in_the_grid() {
        let e = ItemStack::empty();
        let grid = [
            e,
            e,
            e,
            e,
            ItemStack::one(COAL),
            e,
            e,
            ItemStack::one(STICK),
            e,
        ];
        let found = recipes().find_crafting(3, &grid).expect("antorcha");
        assert_eq!(found.result, ItemStack::new(TORCH, 4));
        let small = [ItemStack::one(COAL), e, ItemStack::one(STICK), e];
        assert_eq!(recipes().find_crafting(2, &small).unwrap().index, 0);
        let wrong = [ItemStack::one(STICK), e, ItemStack::one(COAL), e];
        assert!(recipes().find_crafting(2, &wrong).is_none());
    }

    #[test]
    fn shapeless_needs_exactly_its_ingredients() {
        let e = ItemStack::empty();
        let grid = [ItemStack::one(PLANKS), e, e, ItemStack::new(PLANKS, 5)];
        assert_eq!(
            recipes().find_crafting(2, &grid).unwrap().result,
            ItemStack::new(STICK, 4)
        );
        let three = [
            ItemStack::one(PLANKS),
            ItemStack::one(PLANKS),
            e,
            ItemStack::one(PLANKS),
        ];
        assert!(recipes().find_crafting(2, &three).is_none());
    }

    #[test]
    fn input_is_trimmed_to_its_bounds() {
        let e = ItemStack::empty();
        let grid = [e, e, e, e, ItemStack::one(1), ItemStack::one(2), e, e, e];
        let input = CraftingInput::of(3, &grid);
        assert_eq!(
            (input.width, input.height, input.left, input.top),
            (2, 1, 1, 1)
        );
    }

    #[test]
    fn milk_buckets_leave_their_bucket() {
        let milk = mc_registry::domain::item_registry::item_id("milk_bucket").unwrap();
        let bucket = mc_registry::domain::item_registry::item_id("bucket").unwrap();
        let left = remaining_items(&[ItemStack::one(milk), ItemStack::one(1)]);
        assert_eq!(left, vec![ItemStack::one(bucket), ItemStack::empty()]);
    }
}
