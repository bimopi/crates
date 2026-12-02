//! Recetas especiales de vanilla que no son un patrón fijo: teñir cuero, reparar
//! dos herramientas iguales, la vasija decorada, el cohete de fuegos y el adorno de
//! armadura de la herrería.

use mc_registry::domain::item_registry::{item_id, item_name};

use super::{CraftingInput, Ingredient, Template};
use crate::domain::components::{ids, Component, Enchantments};
use crate::domain::item_stack::ItemStack;

/// Colores de los tintes (`DyeColor.textureDiffuseColor`), en orden de `DyeColor`.
const DYE_COLORS: [(&str, i32); 16] = [
    ("white", 16383998),
    ("orange", 16351261),
    ("magenta", 13061821),
    ("light_blue", 3847130),
    ("yellow", 16701501),
    ("lime", 8439583),
    ("pink", 15961002),
    ("gray", 4673362),
    ("light_gray", 10329495),
    ("cyan", 1481884),
    ("purple", 8991416),
    ("blue", 3949738),
    ("brown", 8606770),
    ("green", 6192150),
    ("red", 11546150),
    ("black", 1908001),
];

/// Color del tinte que es este objeto (`DataComponents.DYE` de los `*_dye`).
pub fn dye_color(item_id: i32) -> Option<i32> {
    let name = item_name(item_id)?;
    let color = name.strip_suffix("_dye")?;
    DYE_COLORS
        .iter()
        .find(|(dye, _)| *dye == color)
        .map(|(_, rgb)| *rgb)
}

/// `DyedItemColor.applyDyes`: media de los colores conservando la intensidad.
pub fn apply_dyes(current: Option<i32>, dyes: &[i32]) -> i32 {
    let (mut red, mut green, mut blue, mut intensity, mut count) = (0, 0, 0, 0, 0);
    for color in current.into_iter().chain(dyes.iter().copied()) {
        let (r, g, b) = ((color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF);
        intensity += r.max(g).max(b);
        red += r;
        green += g;
        blue += b;
        count += 1;
    }
    if count == 0 {
        return 0;
    }
    let (r, g, b) = (red / count, green / count, blue / count);
    let average = intensity as f32 / count as f32;
    let result = r.max(g).max(b) as f32;
    let scale = |value: i32| -> i32 {
        if result == 0.0 {
            0
        } else {
            (value as f32 * average / result) as i32
        }
    };
    (scale(r) << 16) | (scale(g) << 8) | scale(b)
}

/// `DyeRecipe`: una pieza teñible y uno o más tintes.
pub fn dye(
    target: &Ingredient,
    dye: &Ingredient,
    result: Template,
    input: &CraftingInput,
) -> Option<ItemStack> {
    if input.ingredient_count() < 2 {
        return None;
    }
    let mut found = None;
    let mut colors = Vec::new();
    for stack in input.stacks() {
        if target.test(stack) {
            if found.is_some() {
                return None;
            }
            found = Some(stack);
        } else if dye.test(stack) {
            colors.push(dye_color(stack.item_id)?);
        } else {
            return None;
        }
    }
    let found = found?;
    if colors.is_empty() {
        return None;
    }
    let current = match found.component(ids::DYED_COLOR) {
        Some(Component::DyedColor(rgb)) => Some(rgb),
        _ => None,
    };
    let rgb = apply_dyes(current, &colors);
    Some(
        result
            .with_components_of(found, 0)
            .edit(|patch| patch.set(Component::DyedColor(rgb))),
    )
}

/// `RepairItemRecipe`: dos objetos iguales con durabilidad se juntan en uno con la
/// suma de lo que les queda más un 5 %. Solo se conservan las maldiciones.
pub fn repair(input: &CraftingInput) -> Option<ItemStack> {
    if input.ingredient_count() != 2 {
        return None;
    }
    let mut stacks = input.stacks();
    let first = stacks.next()?;
    let second = stacks.next()?;
    if first.item_id != second.item_id
        || first.count != 1
        || second.count != 1
        || first.max_damage() <= 0
        || second.max_damage() <= 0
        || !first.is_damageable()
        || !second.is_damageable()
    {
        return None;
    }
    let durability = first.max_damage().max(second.max_damage());
    let remaining = (first.max_damage() - first.damage())
        + (second.max_damage() - second.damage())
        + durability * 5 / 100;
    let mut curses = Enchantments::default();
    for (name, level) in first
        .enchantments()
        .0
        .iter()
        .chain(second.enchantments().0.iter())
    {
        if is_curse(name) {
            curses.set(name, (*level).max(curses.level(name)));
        }
    }
    let mut result = ItemStack::one(first.item_id);
    if durability != result.max_damage() {
        result = result.edit(|patch| patch.set(Component::MaxDamage(durability)));
    }
    Some(
        result
            .with_damage((durability - remaining).max(0))
            .with_enchantments(curses),
    )
}

/// ¿Es una maldición? (tag `minecraft:curse`).
pub fn is_curse(name: &str) -> bool {
    matches!(
        name,
        "minecraft:binding_curse" | "minecraft:vanishing_curse"
    )
}

/// `DecoratedPotRecipe`: cuatro ladrillos o fragmentos en cruz.
pub fn decorated_pot(
    sides: &[Ingredient; 4],
    result: Template,
    input: &CraftingInput,
) -> Option<ItemStack> {
    if input.width != 3 || input.height != 3 || input.ingredient_count() != 4 {
        return None;
    }
    let back = input.get(1, 0);
    let left = input.get(0, 1);
    let right = input.get(2, 1);
    let front = input.get(1, 2);
    if !(sides[0].test(back) && sides[1].test(left) && sides[2].test(right) && sides[3].test(front))
    {
        return None;
    }
    // `PotDecorations`: cuatro `ItemStackTemplate` opcionales (atrás, izquierda, derecha, delante).
    let mut bytes = Vec::new();
    for stack in [back, left, right, front] {
        bytes.push(1);
        write_varint(&mut bytes, stack.item_id);
        write_varint(&mut bytes, 1);
        bytes.extend_from_slice(&[0, 0]);
    }
    Some(result.create().edit(|patch| {
        patch.set(Component::Raw {
            type_id: POT_DECORATIONS,
            bytes,
        })
    }))
}

const POT_DECORATIONS: i32 = 76;
const FIREWORKS: i32 = 71;
const FIREWORK_EXPLOSION: i32 = 70;
const TRIM: i32 = 58;

/// `FireworkRocketRecipe`: un papel, de una a tres pólvoras y estrellas opcionales.
pub fn firework_rocket(
    shell: &Ingredient,
    fuel: &Ingredient,
    star: &Ingredient,
    result: Template,
    input: &CraftingInput,
) -> Option<ItemStack> {
    if input.ingredient_count() < 2 {
        return None;
    }
    let mut has_shell = false;
    let mut fuel_count = 0;
    let mut explosions = Vec::new();
    for stack in input.stacks() {
        if shell.test(stack) {
            if has_shell {
                return None;
            }
            has_shell = true;
        } else if fuel.test(stack) {
            fuel_count += 1;
            if fuel_count > 3 {
                return None;
            }
        } else if star.test(stack) {
            if let Some(Component::Raw { bytes, .. }) = stack.component(FIREWORK_EXPLOSION) {
                explosions.push(bytes);
            }
        } else {
            return None;
        }
    }
    if !has_shell || fuel_count < 1 {
        return None;
    }
    // `Fireworks`: duración de vuelo y la lista de explosiones de las estrellas.
    let mut bytes = Vec::new();
    write_varint(&mut bytes, fuel_count);
    write_varint(&mut bytes, explosions.len() as i32);
    for explosion in explosions {
        bytes.extend_from_slice(&explosion);
    }
    Some(result.create().edit(|patch| {
        patch.set(Component::Raw {
            type_id: FIREWORKS,
            bytes,
        })
    }))
}

/// Materiales de adorno (registro sincronizado, en orden alfabético).
const TRIM_MATERIALS: &[&str] = &[
    "amethyst",
    "copper",
    "diamond",
    "emerald",
    "gold",
    "iron",
    "lapis",
    "netherite",
    "quartz",
    "redstone",
    "resin",
];
/// Patrones de adorno (registro sincronizado, en orden alfabético).
const TRIM_PATTERNS: &[&str] = &[
    "bolt",
    "coast",
    "dune",
    "eye",
    "flow",
    "host",
    "raiser",
    "rib",
    "sentry",
    "shaper",
    "silence",
    "snout",
    "spire",
    "tide",
    "vex",
    "ward",
    "wayfinder",
    "wild",
];

/// Material de adorno que da el objeto (`provides_trim_material`).
pub fn trim_material(item_id: i32) -> Option<&'static str> {
    Some(match item_name(item_id)? {
        "amethyst_shard" => "amethyst",
        "copper_ingot" => "copper",
        "diamond" => "diamond",
        "emerald" => "emerald",
        "gold_ingot" => "gold",
        "iron_ingot" => "iron",
        "lapis_lazuli" => "lapis",
        "netherite_ingot" => "netherite",
        "quartz" => "quartz",
        "redstone" => "redstone",
        "resin_brick" => "resin",
        _ => return None,
    })
}

/// `SmithingTrimRecipe.applyTrim`: la armadura con el adorno (`trim`). Si ya tenía
/// ese mismo adorno no da nada, como vanilla.
pub fn apply_trim(base: ItemStack, addition: ItemStack, pattern: &str) -> Option<ItemStack> {
    let material = trim_material(addition.item_id)?;
    let pattern = pattern.strip_prefix("minecraft:").unwrap_or(pattern);
    let material_id = TRIM_MATERIALS.iter().position(|name| *name == material)? as i32;
    let pattern_id = TRIM_PATTERNS.iter().position(|name| *name == pattern)? as i32;
    // `ByteBufCodecs.holder`: id del registro + 1 (el 0 es un valor directo).
    let mut bytes = Vec::new();
    write_varint(&mut bytes, material_id + 1);
    write_varint(&mut bytes, pattern_id + 1);
    let trim = Component::Raw {
        type_id: TRIM,
        bytes,
    };
    if base.component(TRIM).as_ref() == Some(&trim) {
        return None;
    }
    Some(base.with_count(1).edit(|patch| patch.set(trim)))
}

fn write_varint(out: &mut Vec<u8>, value: i32) {
    let mut remaining = value as u32;
    loop {
        if remaining & !0x7f == 0 {
            out.push(remaining as u8);
            return;
        }
        out.push((remaining & 0x7f) as u8 | 0x80);
        remaining >>= 7;
    }
}

/// Ids de objeto por nombre, para las pruebas y los adaptadores.
pub fn id(name: &str) -> i32 {
    item_id(name).unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::components::ComponentsRef;

    #[test]
    fn dyeing_leather_mixes_like_vanilla() {
        // Un solo tinte rojo deja el color del tinte.
        assert_eq!(apply_dyes(None, &[11546150]), 11546150);
        let red = dye_color(id("red_dye")).unwrap();
        let blue = dye_color(id("blue_dye")).unwrap();
        let mixed = apply_dyes(None, &[red, blue]);
        assert_ne!(mixed, red);
        assert!(dye_color(id("stone")).is_none());
    }

    #[test]
    fn two_worn_pickaxes_repair_into_one() {
        let pick = id("iron_pickaxe");
        let worn = ItemStack::one(pick).with_damage(200);
        let grid = [worn, ItemStack::empty(), ItemStack::empty(), worn];
        let input = CraftingInput::of(2, &grid);
        let repaired = repair(&input).unwrap();
        // Quedan 50 + 50 + 5 % de 250 = 112 de durabilidad: daño 138.
        assert_eq!(repaired.damage(), 138);
        let fresh = ItemStack::one(pick);
        let input = CraftingInput::of(
            2,
            &[
                fresh,
                ItemStack::one(id("stone")),
                ItemStack::empty(),
                ItemStack::empty(),
            ],
        );
        assert!(repair(&input).is_none());
    }

    #[test]
    fn trims_are_applied_once() {
        let helmet = ItemStack::one(id("iron_helmet"));
        let trimmed = apply_trim(helmet, ItemStack::one(id("diamond")), "minecraft:coast").unwrap();
        assert_eq!(
            trimmed.component(TRIM),
            Some(Component::Raw {
                type_id: TRIM,
                bytes: vec![3, 2]
            })
        );
        assert!(apply_trim(trimmed, ItemStack::one(id("diamond")), "coast").is_none());
        assert!(apply_trim(helmet, ItemStack::one(id("stone")), "coast").is_none());
        let _ = ComponentsRef::EMPTY;
    }
}
