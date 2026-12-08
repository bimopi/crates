use mc_registry::domain::item_properties::{self, ItemProperties};

use super::components::enchantment_ids::POTIONS;
use super::components::{
    ids, Component, ComponentsRef, DataComponentPatch, Enchantments, PotionContents, Text,
};

/// Pila de objeto tal como viaja en el protocolo. `count == 0` es una casilla vacía.
/// `item_id` es el id de red del objeto: su índice en el registro de objetos de 26.3, sin sumar nada.
/// `components` es el parche de componentes (nombre, encantamientos, daño...),
/// internado para que la pila siga siendo `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ItemStack {
    pub count: i32,
    pub item_id: i32,
    pub components: ComponentsRef,
}

impl ItemStack {
    pub const fn empty() -> Self {
        Self {
            count: 0,
            item_id: 0,
            components: ComponentsRef::EMPTY,
        }
    }

    /// Pila sin componentes.
    pub const fn new(item_id: i32, count: i32) -> Self {
        Self {
            count,
            item_id,
            components: ComponentsRef::EMPTY,
        }
    }

    pub const fn of(item_id: i32) -> Self {
        Self::new(item_id, 64)
    }

    pub const fn one(item_id: i32) -> Self {
        Self::new(item_id, 1)
    }

    pub const fn is_empty(self) -> bool {
        self.count <= 0
    }

    /// La misma pila (mismos componentes) con otra cantidad; vacía si `count <= 0`.
    pub fn with_count(self, count: i32) -> Self {
        if count <= 0 {
            Self::empty()
        } else {
            Self { count, ..self }
        }
    }

    /// Quita `amount` unidades; vacía si no queda nada.
    pub fn shrink(self, amount: i32) -> Self {
        self.with_count(self.count - amount)
    }

    /// `ItemStack.isSameItemSameComponents`: mismo objeto y mismo parche.
    pub fn same_item_components(self, other: Self) -> bool {
        self.item_id == other.item_id && self.components == other.components
    }

    pub fn properties(self) -> &'static ItemProperties {
        item_properties::item_properties(self.item_id)
    }

    pub fn patch(self) -> std::sync::Arc<DataComponentPatch> {
        self.components.get()
    }

    /// La pila con el parche cambiado por `edit`.
    pub fn edit(self, edit: impl FnOnce(&mut DataComponentPatch)) -> Self {
        let mut patch = (*self.patch()).clone();
        edit(&mut patch);
        Self {
            components: ComponentsRef::intern(patch),
            ..self
        }
    }

    pub fn component(self, type_id: i32) -> Option<Component> {
        if self.components.is_empty() {
            return None;
        }
        self.patch().get(type_id).cloned()
    }

    /// `max_stack_size`: el del parche o el del prototipo.
    pub fn max_stack_size(self) -> i32 {
        match self.component(ids::MAX_STACK_SIZE) {
            Some(Component::MaxStackSize(size)) => size.clamp(1, 99),
            _ => self.properties().max_stack.max(1),
        }
    }

    /// `max_damage`: el del parche o el del prototipo; 0 si no se gasta.
    pub fn max_damage(self) -> i32 {
        match self.component(ids::MAX_DAMAGE) {
            Some(Component::MaxDamage(damage)) => damage,
            _ if self.patch_removes(ids::MAX_DAMAGE) => 0,
            _ => self.properties().max_damage,
        }
    }

    fn patch_removes(self, type_id: i32) -> bool {
        !self.components.is_empty() && self.patch().is_removed(type_id)
    }

    /// `ItemStack.isDamageableItem`: tiene durabilidad, no es irrompible y no se quitó el daño.
    pub fn is_damageable(self) -> bool {
        self.max_damage() > 0
            && self.component(ids::UNBREAKABLE).is_none()
            && !self.patch_removes(ids::DAMAGE)
    }

    pub fn damage(self) -> i32 {
        match self.component(ids::DAMAGE) {
            Some(Component::Damage(damage)) => damage,
            _ => 0,
        }
    }

    /// `setDamage`: entre 0 y la durabilidad máxima. El daño 0 es el del prototipo,
    /// así que no queda en el parche (igual que vanilla).
    pub fn with_damage(self, damage: i32) -> Self {
        let damage = damage.clamp(0, self.max_damage().max(0));
        self.edit(|patch| {
            if damage == 0 {
                patch.clear(ids::DAMAGE);
            } else {
                patch.set(Component::Damage(damage));
            }
        })
    }

    /// Gasta `amount` puntos de durabilidad (sin contar irrompibilidad). Devuelve
    /// la pila resultante; vacía si se rompe.
    pub fn damaged_by(self, amount: i32) -> Self {
        if !self.is_damageable() || amount <= 0 {
            return self;
        }
        let damage = self.damage() + amount;
        if damage >= self.max_damage() {
            Self::empty()
        } else {
            self.with_damage(damage)
        }
    }

    /// Mismo objeto y mismos componentes: se pueden apilar juntos (nombre de la fase 3
    /// para `same_item_components`).
    pub fn stacks_with(self, other: Self) -> bool {
        self.same_item_components(other)
    }

    /// Tamaño máximo de la pila (nombre de la fase 3 para `max_stack_size`).
    pub fn max_stack(self) -> i32 {
        self.max_stack_size()
    }

    /// Id de registro de la poción base (`minecraft:potion_contents`), si la lleva. Es
    /// el índice en `POTIONS` (orden de `Potions.java`), el mismo que usan los efectos.
    pub fn potion(self) -> Option<i32> {
        match self.component(ids::POTION_CONTENTS) {
            Some(Component::PotionContents(contents)) => contents
                .potion
                .as_deref()
                .and_then(|name| POTIONS.iter().position(|known| *known == name))
                .map(|index| index as i32),
            _ => None,
        }
    }

    /// Pone (o quita, con `None`) la poción base por su id de registro.
    pub fn with_potion(self, potion: Option<i32>) -> Self {
        let name = potion
            .and_then(|id| usize::try_from(id).ok())
            .and_then(|id| POTIONS.get(id));
        self.edit(|patch| match name {
            Some(name) => patch.set(Component::PotionContents(PotionContents {
                potion: Some((*name).to_owned()),
                custom_color: None,
            })),
            None => patch.clear(ids::POTION_CONTENTS),
        })
    }

    /// Encantamientos del objeto (no los guardados de un libro).
    pub fn enchantments(self) -> Enchantments {
        match self.component(ids::ENCHANTMENTS) {
            Some(Component::Enchantments(enchantments)) => enchantments,
            _ => Enchantments::default(),
        }
    }

    /// Encantamientos guardados de un libro encantado.
    pub fn stored_enchantments(self) -> Enchantments {
        match self.component(ids::STORED_ENCHANTMENTS) {
            Some(Component::StoredEnchantments(enchantments)) => enchantments,
            _ => Enchantments::default(),
        }
    }

    pub fn enchantment_level(self, name: &str) -> i32 {
        self.enchantments().level(name)
    }

    /// Duración de vuelo (`1..=3`) del componente `minecraft:fireworks` (`71`), si la lleva.
    pub fn firework_flight(self) -> u8 {
        match self.component(71) {
            Some(Component::Raw { bytes, .. }) if !bytes.is_empty() => bytes[0].clamp(1, 3),
            _ => 1,
        }
    }

    pub fn with_enchantments(self, enchantments: Enchantments) -> Self {
        self.edit(|patch| {
            if enchantments.is_empty() {
                patch.clear(ids::ENCHANTMENTS);
            } else {
                patch.set(Component::Enchantments(enchantments));
            }
        })
    }

    pub fn with_stored_enchantments(self, enchantments: Enchantments) -> Self {
        self.edit(|patch| {
            if enchantments.is_empty() {
                patch.clear(ids::STORED_ENCHANTMENTS);
            } else {
                patch.set(Component::StoredEnchantments(enchantments));
            }
        })
    }

    pub fn custom_name(self) -> Option<Text> {
        match self.component(ids::CUSTOM_NAME) {
            Some(Component::CustomName(text)) => Some(text),
            _ => None,
        }
    }

    /// Pone (o quita, con `None`) el nombre propio del objeto.
    pub fn with_custom_name(self, name: Option<Text>) -> Self {
        self.edit(|patch| match name {
            Some(text) => patch.set(Component::CustomName(text)),
            None => patch.clear(ids::CUSTOM_NAME),
        })
    }

    /// `repair_cost` del yunque.
    pub fn repair_cost(self) -> i32 {
        match self.component(ids::REPAIR_COST) {
            Some(Component::RepairCost(cost)) => cost,
            _ => 0,
        }
    }

    pub fn with_repair_cost(self, cost: i32) -> Self {
        self.edit(|patch| {
            if cost == 0 {
                patch.clear(ids::REPAIR_COST);
            } else {
                patch.set(Component::RepairCost(cost));
            }
        })
    }

    /// Contenido guardado (caja de shulker), si lo tiene.
    pub fn container(self) -> Vec<ItemStack> {
        match self.component(ids::CONTAINER) {
            Some(Component::Container(items)) => items,
            _ => Vec::new(),
        }
    }

    pub fn with_container(self, items: Vec<ItemStack>) -> Self {
        let mut items = items;
        while items.last().is_some_and(|stack| stack.is_empty()) {
            items.pop();
        }
        self.edit(|patch| {
            if items.is_empty() {
                patch.clear(ids::CONTAINER);
            } else {
                patch.set(Component::Container(items));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIAMOND_PICKAXE: i32 = 1052;

    #[test]
    fn plain_stacks_have_no_components() {
        let stone = ItemStack::of(1);
        assert!(stone.components.is_empty());
        assert_eq!(stone.max_stack_size(), 64);
        assert!(!stone.is_damageable());
        assert_eq!(stone, ItemStack::new(1, 64));
    }

    #[test]
    fn damage_wears_tools_until_they_break() {
        let pick = ItemStack::one(DIAMOND_PICKAXE);
        assert_eq!(pick.max_damage(), 1561);
        assert_eq!(pick.max_stack_size(), 1);
        let worn = pick.damaged_by(10);
        assert_eq!(worn.damage(), 10);
        assert!(!worn.same_item_components(pick));
        assert_eq!(worn.with_damage(0), pick);
        assert!(pick.damaged_by(1561).is_empty());
        let unbreakable = pick.edit(|patch| patch.set(Component::Unbreakable));
        assert_eq!(unbreakable.damaged_by(5), unbreakable);
    }

    #[test]
    fn enchantments_and_names_live_in_the_patch() {
        let mut enchantments = Enchantments::default();
        enchantments.set("silk_touch", 1);
        let pick = ItemStack::one(DIAMOND_PICKAXE).with_enchantments(enchantments);
        assert_eq!(pick.enchantment_level("minecraft:silk_touch"), 1);
        let named = pick.with_custom_name(Some(Text::plain("Pico")));
        assert_eq!(
            named
                .custom_name()
                .and_then(|text| text.plain_text())
                .as_deref(),
            Some("Pico")
        );
        assert_eq!(named.with_custom_name(None), pick);
        assert_eq!(pick.with_count(0), ItemStack::empty());
        assert_eq!(pick.with_count(1).components, pick.components);
    }

    #[test]
    fn potions_keep_their_registry_id() {
        let bottle = ItemStack::one(5).with_potion(Some(25));
        assert_eq!(bottle.potion(), Some(25));
        assert!(!bottle.stacks_with(ItemStack::one(5)));
        assert_eq!(bottle.with_potion(None), ItemStack::one(5));
    }
}
