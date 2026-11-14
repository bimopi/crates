/// Propiedades de comida de un objeto, tomadas de `Foods` de 26.3.
/// `item_id` es el id de red del objeto: su índice en el registro de objetos de 26.3, sin sumar nada.
/// La tabla está ordenada por `item_id` para poder buscarla con bisección.
pub struct Food {
    pub item_id: i32,
    pub nutrition: i32,
    pub saturation_modifier: f32,
    pub always_edible: bool,
}

pub const FOODS: &[Food] = &[
    Food {
        item_id: 1007,
        nutrition: 4,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1061,
        nutrition: 6,
        saturation_modifier: 0.6,
        always_edible: false,
    },
    Food {
        item_id: 1067,
        nutrition: 5,
        saturation_modifier: 0.6,
        always_edible: false,
    },
    Food {
        item_id: 1097,
        nutrition: 3,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1098,
        nutrition: 8,
        saturation_modifier: 0.8,
        always_edible: false,
    },
    Food {
        item_id: 1100,
        nutrition: 4,
        saturation_modifier: 1.2,
        always_edible: true,
    },
    Food {
        item_id: 1101,
        nutrition: 4,
        saturation_modifier: 1.2,
        always_edible: true,
    },
    Food {
        item_id: 1190,
        nutrition: 2,
        saturation_modifier: 0.1,
        always_edible: false,
    },
    Food {
        item_id: 1191,
        nutrition: 2,
        saturation_modifier: 0.1,
        always_edible: false,
    },
    Food {
        item_id: 1192,
        nutrition: 1,
        saturation_modifier: 0.1,
        always_edible: false,
    },
    Food {
        item_id: 1193,
        nutrition: 1,
        saturation_modifier: 0.1,
        always_edible: false,
    },
    Food {
        item_id: 1194,
        nutrition: 5,
        saturation_modifier: 0.6,
        always_edible: false,
    },
    Food {
        item_id: 1195,
        nutrition: 6,
        saturation_modifier: 0.8,
        always_edible: false,
    },
    Food {
        item_id: 1236,
        nutrition: 2,
        saturation_modifier: 0.1,
        always_edible: false,
    },
    Food {
        item_id: 1256,
        nutrition: 2,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1257,
        nutrition: 1,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1260,
        nutrition: 3,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1261,
        nutrition: 8,
        saturation_modifier: 0.8,
        always_edible: false,
    },
    Food {
        item_id: 1262,
        nutrition: 2,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1263,
        nutrition: 6,
        saturation_modifier: 0.6,
        always_edible: false,
    },
    Food {
        item_id: 1264,
        nutrition: 4,
        saturation_modifier: 0.1,
        always_edible: false,
    },
    Food {
        item_id: 1272,
        nutrition: 2,
        saturation_modifier: 0.8,
        always_edible: false,
    },
    Food {
        item_id: 1378,
        nutrition: 3,
        saturation_modifier: 0.6,
        always_edible: false,
    },
    Food {
        item_id: 1379,
        nutrition: 1,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1380,
        nutrition: 5,
        saturation_modifier: 0.6,
        always_edible: false,
    },
    Food {
        item_id: 1381,
        nutrition: 2,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1383,
        nutrition: 6,
        saturation_modifier: 1.2,
        always_edible: false,
    },
    Food {
        item_id: 1392,
        nutrition: 8,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1400,
        nutrition: 3,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1401,
        nutrition: 5,
        saturation_modifier: 0.6,
        always_edible: false,
    },
    Food {
        item_id: 1402,
        nutrition: 10,
        saturation_modifier: 0.6,
        always_edible: false,
    },
    Food {
        item_id: 1415,
        nutrition: 2,
        saturation_modifier: 0.3,
        always_edible: false,
    },
    Food {
        item_id: 1416,
        nutrition: 6,
        saturation_modifier: 0.8,
        always_edible: false,
    },
    Food {
        item_id: 1434,
        nutrition: 4,
        saturation_modifier: 0.3,
        always_edible: true,
    },
    Food {
        item_id: 1438,
        nutrition: 1,
        saturation_modifier: 0.6,
        always_edible: false,
    },
    Food {
        item_id: 1440,
        nutrition: 6,
        saturation_modifier: 0.6,
        always_edible: false,
    },
    Food {
        item_id: 1492,
        nutrition: 6,
        saturation_modifier: 0.6,
        always_edible: true,
    },
    Food {
        item_id: 1525,
        nutrition: 2,
        saturation_modifier: 0.1,
        always_edible: false,
    },
    Food {
        item_id: 1526,
        nutrition: 2,
        saturation_modifier: 0.1,
        always_edible: false,
    },
    Food {
        item_id: 1533,
        nutrition: 6,
        saturation_modifier: 0.1,
        always_edible: true,
    },
];

/// Comida de un objeto, si la hay.
pub fn food(item_id: i32) -> Option<&'static Food> {
    FOODS
        .binary_search_by_key(&item_id, |entry| entry.item_id)
        .ok()
        .map(|index| &FOODS[index])
}

/// Saturación que aporta comerla: nutrición × modificador × 2, como `FoodData.eat`.
pub fn saturation(food: &Food) -> f32 {
    food.nutrition as f32 * food.saturation_modifier * 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_foods_match_the_26_3_registry() {
        assert_eq!(food(1007).map(|food| food.nutrition), Some(4)); // apple
        assert_eq!(food(1067).map(|food| food.nutrition), Some(5)); // bread
        assert_eq!(food(1261).map(|food| food.nutrition), Some(8)); // cooked_beef
        assert!(food(1007).is_some_and(|food| !food.always_edible));
        assert!(food(1100).is_some_and(|food| food.always_edible)); // golden_apple
        assert!(food(1).is_none()); // la piedra no es comida
    }

    #[test]
    fn table_is_sorted_and_ids_are_unique() {
        for pair in FOODS.windows(2) {
            assert!(pair[0].item_id < pair[1].item_id);
        }
    }

    #[test]
    fn saturation_is_nutrition_times_modifier_times_two() {
        let apple = food(1007).unwrap();
        assert!((saturation(apple) - 2.4).abs() < 0.001);
        let golden = food(1100).unwrap();
        assert!((saturation(golden) - 9.6).abs() < 0.001);
    }
}
