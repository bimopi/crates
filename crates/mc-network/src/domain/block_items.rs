#[path = "tables/item_states.rs"]
mod item_states;

pub use item_states::ITEM_STATES;

pub fn state_for_item(item_id: i32) -> Option<i32> {
    ITEM_STATES
        .binary_search_by_key(&item_id, |row| row.0)
        .ok()
        .map(|index| ITEM_STATES[index].1)
}

pub fn item_for_state(state: i32) -> Option<i32> {
    ITEM_STATES
        .iter()
        .find(|row| row.1 == state)
        .map(|row| row.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::block_palette;

    #[test]
    fn palette_states_match_the_official_defaults() {
        for block in block_palette::BLOCKS {
            assert_eq!(
                state_for_item(block.item_id),
                Some(block.state),
                "{}",
                block.name
            );
        }
    }

    #[test]
    fn unknown_items_do_not_place_a_block() {
        assert_eq!(state_for_item(0), None);
        assert_eq!(item_for_state(1), Some(1));
        assert_eq!(item_for_state(0), None);
    }

    #[test]
    fn network_item_ids_are_the_registry_indices() {
        // Índices del registro de objetos de 26.3 (BuiltInRegistries.ITEM.getId).
        assert_eq!(block_palette::by_name("stone").map(|b| b.item_id), Some(1));
        assert_eq!(block_palette::by_name("dirt").map(|b| b.item_id), Some(55));
        assert_eq!(block_palette::by_name("sand").map(|b| b.item_id), Some(88));
        assert_eq!(
            block_palette::by_name("oak_log").map(|b| b.item_id),
            Some(163)
        );
        assert_eq!(
            block_palette::by_name("obsidian").map(|b| b.item_id),
            Some(394)
        );
        let sand = block_palette::by_name("sand").unwrap();
        assert_eq!(item_for_state(sand.state), Some(88));
    }
    #[test]
    fn item_ids_are_sorted_for_binary_search() {
        for pair in ITEM_STATES.windows(2) {
            assert!(pair[0].0 < pair[1].0);
        }
    }
}
