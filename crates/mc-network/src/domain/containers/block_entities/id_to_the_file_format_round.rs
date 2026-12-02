
#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::components::ComponentsRef;
    use crate::domain::crafting::{Ingredient, Recipe, RecipeEntry, Template};
    use mc_registry::domain::item_registry::item_id;

    fn id(name: &str) -> i32 {
        item_id(name).unwrap()
    }

    fn smelting() -> Recipes {
        Recipes::new(vec![RecipeEntry {
            id: "minecraft:iron_ingot".into(),
            group: String::new(),
            category: "misc".into(),
            show_notification: true,
            recipe: Recipe::Cooking {
                kind: CookingKind::Smelting,
                ingredient: Ingredient::new(vec![id("raw_iron")]),
                result: Template {
                    item_id: id("iron_ingot"),
                    count: 1,
                    components: ComponentsRef::EMPTY,
                },
                experience: 0.7,
                time: 200,
            },
        }])
    }

    #[test]
    fn a_furnace_smelts_with_coal_like_vanilla() {
        let recipes = smelting();
        let mut furnace = BlockEntity::new(ContainerBlock::Furnace(CookingKind::Smelting));
        furnace.items[0] = ItemStack::new(id("raw_iron"), 9);
        furnace.items[1] = ItemStack::one(id("coal"));
        let first = tick_furnace(&mut furnace, CookingKind::Smelting, &recipes);
        assert_eq!(first.lit_changed, Some(true));
        assert!(furnace.items[1].is_empty());
        assert_eq!(furnace.furnace.lit_duration, 1600);
        for _ in 0..199 {
            tick_furnace(&mut furnace, CookingKind::Smelting, &recipes);
        }
        assert_eq!(furnace.items[2], ItemStack::one(id("iron_ingot")));
        assert_eq!(furnace.items[0].count, 8);
        // Un carbón cuece 8 objetos (1600 tics).
        for _ in 0..1400 {
            tick_furnace(&mut furnace, CookingKind::Smelting, &recipes);
        }
        assert_eq!(furnace.items[2].count, 8);
        let last = tick_furnace(&mut furnace, CookingKind::Smelting, &recipes);
        assert_eq!(last.lit_changed, Some(false));
        assert!((furnace.furnace.stored_xp - 5.6).abs() < 1e-3);
    }

    #[test]
    fn a_lava_bucket_leaves_the_bucket_and_blast_furnaces_burn_twice_as_fast() {
        let lava = ItemStack::one(id("lava_bucket"));
        assert_eq!(burn_duration(CookingKind::Blasting, lava), 10000);
        let recipes = smelting();
        let mut furnace = BlockEntity::new(ContainerBlock::Furnace(CookingKind::Smelting));
        furnace.items[0] = ItemStack::one(id("raw_iron"));
        furnace.items[1] = lava;
        tick_furnace(&mut furnace, CookingKind::Smelting, &recipes);
        assert_eq!(furnace.items[1], ItemStack::one(id("bucket")));
    }

    #[test]
    fn hoppers_move_one_item_every_eight_ticks() {
        let mut entities = BlockEntities::default();
        let chest_above = BlockCoord::new(0, 65, 0);
        let hopper = BlockCoord::new(0, 64, 0);
        let chest_below = BlockCoord::new(0, 63, 0);
        entities
            .get_or_create(Dimension::Overworld, chest_above, ContainerBlock::Chest)
            .items[0] = ItemStack::new(1, 3);
        entities.get_or_create(Dimension::Overworld, hopper, ContainerBlock::Hopper);
        entities.get_or_create(Dimension::Overworld, chest_below, ContainerBlock::Chest);
        assert!(entities.tick_hopper(Dimension::Overworld, hopper, "down", true));
        assert_eq!(
            entities.get(Dimension::Overworld, hopper).unwrap().items[0],
            ItemStack::one(1)
        );
        for _ in 0..7 {
            assert!(!entities.tick_hopper(Dimension::Overworld, hopper, "down", true));
        }
        assert!(entities.tick_hopper(Dimension::Overworld, hopper, "down", true));
        assert_eq!(
            entities
                .get(Dimension::Overworld, chest_below)
                .unwrap()
                .items[0],
            ItemStack::one(1)
        );
        assert_eq!(
            entities
                .get(Dimension::Overworld, chest_above)
                .unwrap()
                .items[0],
            ItemStack::one(1)
        );
        // Apagada por redstone no hace nada.
        for _ in 0..20 {
            assert!(!entities.tick_hopper(Dimension::Overworld, hopper, "down", false));
        }
    }

    #[test]
    fn the_same_coordinates_in_two_dimensions_do_not_share_a_chest() {
        let mut entities = BlockEntities::default();
        let at = BlockCoord::new(4, 64, 4);
        entities
            .get_or_create(Dimension::Nether, at, ContainerBlock::Chest)
            .items[0] = ItemStack::new(3, 5);
        // Una tolva del overworld no tira del cofre del Nether que hay en la misma columna.
        let hopper = BlockCoord::new(4, 63, 4);
        entities.get_or_create(Dimension::Overworld, hopper, ContainerBlock::Hopper);
        assert!(!entities.tick_hopper(Dimension::Overworld, hopper, "up", true));
        assert_eq!(
            entities.get(Dimension::Nether, at).unwrap().items[0].count,
            5
        );
        entities
            .get_or_create(Dimension::Overworld, at, ContainerBlock::Chest)
            .items[0] = ItemStack::new(1, 2);
        entities
            .get_or_create(Dimension::End, at, ContainerBlock::Chest)
            .items[1] = ItemStack::new(7, 1);

        let text = entities.render();
        let overworld = text
            .lines()
            .find(|line| line.starts_with("4 64 4 chest") && !line.contains("dim="));
        assert!(overworld.is_some(), "{text}");
        assert!(text.contains("dim=the_nether"));
        assert!(text.contains("dim=the_end"));
        let back = BlockEntities::parse(&text);
        assert_eq!(
            back.get(Dimension::Overworld, at).unwrap().items[0].count,
            2
        );
        assert_eq!(back.get(Dimension::Nether, at).unwrap().items[0].count, 5);
        assert_eq!(back.get(Dimension::End, at).unwrap().items[1].count, 1);
        assert!(back.get(Dimension::Nether, hopper).is_none());

        // Una línea antigua, sin `dim`, sigue siendo del overworld.
        let old = BlockEntities::parse("#be1\n8 70 8 chest items=\n");
        assert!(old
            .get(Dimension::Overworld, BlockCoord::new(8, 70, 8))
            .is_some());
        assert!(old
            .get(Dimension::Nether, BlockCoord::new(8, 70, 8))
            .is_none());
        assert!(old.get(Dimension::End, BlockCoord::new(8, 70, 8)).is_none());
    }

    #[test]
    fn the_file_format_round_trips() {
        let mut entities = BlockEntities::default();
        let named = ItemStack::one(id("diamond_sword")).with_damage(3);
        entities
            .get_or_create(
                Dimension::Overworld,
                BlockCoord::new(1, 2, 3),
                ContainerBlock::Chest,
            )
            .items[4] = named;
        let furnace = entities.get_or_create(
            Dimension::Overworld,
            BlockCoord::new(-5, 70, 9),
            ContainerBlock::Furnace(CookingKind::Blasting),
        );
        furnace.furnace.lit_time = 40;
        furnace.furnace.stored_xp = 1.5;
        furnace.items[2] = ItemStack::new(id("iron_ingot"), 3);
        entities
            .get_or_create(
                Dimension::Overworld,
                BlockCoord::new(0, 0, 0),
                ContainerBlock::Barrel,
            )
            .loot_table = Some(("minecraft:chests/simple_dungeon".into(), 42));
        let text = entities.render();
        assert!(!text.contains("dim="));
        let back = BlockEntities::parse(&text);
        assert_eq!(back.len(), 3);
        for position in entities.positions_in(Dimension::Overworld) {
            assert_eq!(
                back.get(Dimension::Overworld, position),
                entities.get(Dimension::Overworld, position)
            );
        }
        assert!(BlockEntities::parse("basura\n1 2 3 nada x\n").is_empty());
    }
}
