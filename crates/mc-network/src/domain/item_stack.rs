/// Pila de objeto tal como viaja en el protocolo. `count == 0` es una casilla vacía.
/// `item_id` es el id de red del objeto: su índice en el registro de objetos de 26.3, sin sumar nada.
///
/// De los componentes de vanilla solo se guardan los que el juego usa hoy: el
/// desgaste (`minecraft:damage`) y la poción (`minecraft:potion_contents`). Dos pilas
/// solo se juntan si también coinciden en ellos, como `ItemStack.isSameItemSameComponents`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemStack {
    pub count: i32,
    pub item_id: i32,
    /// Desgaste acumulado (`minecraft:damage`). 0 en lo que no se gasta.
    pub damage: i32,
    /// Id de registro de la poción (`minecraft:potion_contents`), si la lleva.
    pub potion: Option<i32>,
}

impl ItemStack {
    pub const fn empty() -> Self {
        Self::new(0, 0)
    }

    /// Pila sin componentes.
    pub const fn new(item_id: i32, count: i32) -> Self {
        Self {
            count,
            item_id,
            damage: 0,
            potion: None,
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

    /// La misma pila (objeto y componentes) con otra cantidad.
    pub const fn with_count(self, count: i32) -> Self {
        Self { count, ..self }
    }

    /// Mismo objeto y mismos componentes: se pueden apilar juntos.
    pub fn stacks_with(self, other: ItemStack) -> bool {
        self.item_id == other.item_id && self.damage == other.damage && self.potion == other.potion
    }

    /// Tamaño máximo de la pila de este objeto (`max_stack_size`).
    pub fn max_stack(self) -> i32 {
        super::combat::durability::max_stack_size(self.item_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_equal_components_stack() {
        let sword = ItemStack::one(5);
        let worn = ItemStack { damage: 3, ..sword };
        assert!(sword.stacks_with(sword));
        assert!(!sword.stacks_with(worn));
        let potion = ItemStack { potion: Some(1), ..sword };
        assert!(!sword.stacks_with(potion));
        assert_eq!(worn.with_count(4).damage, 3);
    }
}
