//! Recetas del data pack (`net.minecraft.world.item.crafting`).
//!
//! Las recetas llegan ya resueltas a ids de objeto (los tags expandidos) desde el
//! adaptador `adapters::recipes`; aquí solo está la lógica pura: buscar la receta
//! de una rejilla, montar el resultado y decir qué queda en la rejilla al fabricar.

pub mod special;

use super::components::{ids, ComponentsRef};
use super::item_stack::ItemStack;

/// Un ingrediente: los objetos que valen en esa casilla (ya sin tags), ordenados.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ingredient(pub Vec<i32>);

impl Ingredient {
    pub fn new(mut items: Vec<i32>) -> Self {
        items.sort_unstable();
        items.dedup();
        Self(items)
    }

    /// `Ingredient.test`: cuenta el tipo de objeto, no sus componentes.
    pub fn test(&self, stack: ItemStack) -> bool {
        !stack.is_empty() && self.0.binary_search(&stack.item_id).is_ok()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// `item_id` de un resultado de transmutación que es el mismo objeto de la entrada.
pub const SAME_AS_INPUT: i32 = -1;

/// El objeto que da una receta (`ItemStackTemplate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Template {
    pub item_id: i32,
    pub count: i32,
    pub components: ComponentsRef,
}

impl Template {
    pub fn create(self) -> ItemStack {
        ItemStack {
            count: self.count,
            item_id: self.item_id,
            components: self.components,
        }
    }

    /// `TransmuteRecipe.createWithOriginalComponents`: el resultado con el parche del
    /// objeto de entrada y, encima, el de la receta.
    pub fn with_components_of(self, input: ItemStack, extra_count: i32) -> ItemStack {
        let mut patch = (*input.patch()).clone();
        for entry in self.components.get().entries() {
            patch.push_entry(entry.clone());
        }
        ItemStack {
            count: self.count + extra_count,
            item_id: if self.item_id == SAME_AS_INPUT {
                input.item_id
            } else {
                self.item_id
            },
            components: ComponentsRef::intern(patch),
        }
    }
}

/// Tipo de horno de una receta de cocina.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CookingKind {
    Smelting,
    Blasting,
    Smoking,
    Campfire,
}

impl CookingKind {
    /// `cookingtime` por defecto si la receta no lo dice.
    pub fn default_time(self) -> i32 {
        match self {
            Self::Smelting => 200,
            _ => 100,
        }
    }
}

/// Una receta del data pack.
#[derive(Debug, Clone, PartialEq)]
pub enum Recipe {
    Shaped {
        width: usize,
        height: usize,
        /// `None` es una casilla vacía del patrón.
        cells: Vec<Option<Ingredient>>,
        result: Template,
    },
    Shapeless {
        ingredients: Vec<Ingredient>,
        result: Template,
    },
    Transmute {
        input: Ingredient,
        material: Ingredient,
        min_materials: i32,
        max_materials: i32,
        add_material_count: bool,
        result: Template,
    },
    Dye {
        target: Ingredient,
        dye: Ingredient,
        result: Template,
    },
    Imbue {
        source: Ingredient,
        material: Ingredient,
        result: Template,
    },
    RepairItem,
    DecoratedPot {
        sides: [Ingredient; 4],
        result: Template,
    },
    FireworkRocket {
        shell: Ingredient,
        fuel: Ingredient,
        star: Ingredient,
        result: Template,
    },
    /// Recetas especiales que aún no se fabrican (estandartes, mapas, estrellas...).
    UnsupportedSpecial,
    Cooking {
        kind: CookingKind,
        ingredient: Ingredient,
        result: Template,
        experience: f32,
        time: i32,
    },
    Stonecutting {
        ingredient: Ingredient,
        result: Template,
    },
    SmithingTransform {
        template: Ingredient,
        base: Ingredient,
        addition: Ingredient,
        result: Template,
    },
    SmithingTrim {
        template: Ingredient,
        base: Ingredient,
        addition: Ingredient,
        /// Patrón de adorno (`minecraft:coast`).
        pattern: String,
    },
    /// Soporte de pociones: frasco (con su poción base, si se pide) + reactivo.
    Brewing {
        input: Ingredient,
        potions: Option<Vec<String>>,
        reagent: Ingredient,
        output: Template,
    },
}

impl Recipe {
    pub fn is_crafting(&self) -> bool {
        !matches!(
            self,
            Self::Cooking { .. }
                | Self::Stonecutting { .. }
                | Self::SmithingTransform { .. }
                | Self::SmithingTrim { .. }
                | Self::Brewing { .. }
        )
    }

    /// El objeto que enseña el libro de recetas, si la receta tiene uno fijo.
    pub fn result_item(&self) -> Option<Template> {
        match self {
            Self::Shaped { result, .. }
            | Self::Shapeless { result, .. }
            | Self::Transmute { result, .. }
            | Self::Dye { result, .. }
            | Self::Imbue { result, .. }
            | Self::DecoratedPot { result, .. }
            | Self::FireworkRocket { result, .. }
            | Self::Cooking { result, .. }
            | Self::Stonecutting { result, .. }
            | Self::SmithingTransform { result, .. } => Some(*result),
            Self::Brewing { output, .. } => Some(*output),
            _ => None,
        }
    }
}

/// Receta con su identificador y sus datos del libro de recetas.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeEntry {
    /// `minecraft:oak_planks`.
    pub id: String,
    pub group: String,
    /// `building`, `redstone`, `equipment`, `misc`, `food`, `blocks`...
    pub category: String,
    pub show_notification: bool,
    pub recipe: Recipe,
}

/// Lo que hay en la rejilla, recortado a las filas y columnas con algo (`CraftingInput.of`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraftingInput {
    pub width: usize,
    pub height: usize,
    pub items: Vec<ItemStack>,
    /// Columna y fila de la rejilla original donde empieza el recorte.
    pub left: usize,
    pub top: usize,
}

impl CraftingInput {
    /// `grid` va por filas, de `grid_width` de ancho.
    pub fn of(grid_width: usize, grid: &[ItemStack]) -> Self {
        let grid_height = grid.len().checked_div(grid_width).unwrap_or(0);
        let filled = |x: usize, y: usize| !grid[y * grid_width + x].is_empty();
        let mut left = grid_width;
        let mut right = 0;
        let mut top = grid_height;
        let mut bottom = 0;
        for y in 0..grid_height {
            for x in 0..grid_width {
                if filled(x, y) {
                    left = left.min(x);
                    right = right.max(x);
                    top = top.min(y);
                    bottom = bottom.max(y);
                }
            }
        }
        if left > right {
            return Self {
                width: 0,
                height: 0,
                items: Vec::new(),
                left: 0,
                top: 0,
            };
        }
        let width = right - left + 1;
        let height = bottom - top + 1;
        let mut items = Vec::with_capacity(width * height);
        for y in top..=bottom {
            for x in left..=right {
                items.push(grid[y * grid_width + x]);
            }
        }
        Self {
            width,
            height,
            items,
            left,
            top,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, x: usize, y: usize) -> ItemStack {
        self.items[y * self.width + x]
    }

    /// `ingredientCount`: casillas no vacías.
    pub fn ingredient_count(&self) -> usize {
        self.items.iter().filter(|stack| !stack.is_empty()).count()
    }

    pub fn stacks(&self) -> impl Iterator<Item = ItemStack> + '_ {
        self.items.iter().copied().filter(|stack| !stack.is_empty())
    }
}

/// Todas las recetas, en el orden del data pack.
#[derive(Debug, Clone, Default)]
pub struct Recipes {
    pub entries: Vec<RecipeEntry>,
    /// Tags de objeto ya resueltos (`minecraft:planks` → ids), para el yunque y otros.
    pub item_tags: std::collections::HashMap<String, Vec<i32>>,
}

/// Una receta de fabricación que encaja con la rejilla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraftMatch {
    pub index: usize,
    pub result: ItemStack,
}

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
