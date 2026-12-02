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
include!("new_to_milk_buckets_leave_their.rs");
