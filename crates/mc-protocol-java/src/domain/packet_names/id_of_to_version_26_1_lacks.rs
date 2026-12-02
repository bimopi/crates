
/// Juego, cliente -> servidor, 26.3.
pub static PLAY_SERVERBOUND_26_3: &[&str] = &[
    "ACCEPT_TELEPORTATION",
    "ATTACK",
    "BLOCK_ENTITY_TAG_QUERY",
    "BUNDLE_ITEM_SELECTED",
    "CHANGE_DIFFICULTY",
    "CHANGE_GAME_MODE",
    "CHAT_ACK",
    "CHAT_COMMAND",
    "CHAT_COMMAND_SIGNED",
    "CHAT",
    "CHAT_SESSION_UPDATE",
    "CHUNK_BATCH_RECEIVED",
    "CLIENT_COMMAND",
    "CLIENT_TICK_END",
    "CLIENT_INFORMATION",
    "COMMAND_SUGGESTION",
    "CONFIGURATION_ACKNOWLEDGED",
    "CONTAINER_BUTTON_CLICK",
    "CONTAINER_CLICK",
    "CONTAINER_CLOSE",
    "CONTAINER_SLOT_STATE_CHANGED",
    "COOKIE_RESPONSE",
    "CUSTOM_PAYLOAD",
    "DEBUG_SUBSCRIPTION_REQUEST",
    "EDIT_BOOK",
    "ENTITY_TAG_QUERY",
    "INTERACT",
    "JIGSAW_GENERATE",
    "KEEP_ALIVE",
    "LOCK_DIFFICULTY",
    "MOVE_PLAYER_POS",
    "MOVE_PLAYER_POS_ROT",
    "MOVE_PLAYER_ROT",
    "MOVE_PLAYER_STATUS_ONLY",
    "MOVE_VEHICLE",
    "PADDLE_BOAT",
    "PICK_ITEM_FROM_BLOCK",
    "PICK_ITEM_FROM_ENTITY",
    "PING_REQUEST",
    "PLACE_RECIPE",
    "PLAYER_ABILITIES",
    "PLAYER_ACTION",
    "PLAYER_COMMAND",
    "PLAYER_INPUT",
    "PLAYER_LOADED",
    "PONG",
    "PUNCH",
    "RECIPE_BOOK_CHANGE_SETTINGS",
    "RECIPE_BOOK_SEEN_RECIPE",
    "RENAME_ITEM",
    "RESOURCE_PACK",
    "SEEN_ADVANCEMENTS",
    "SELECT_TRADE",
    "SET_BEACON",
    "SET_CARRIED_ITEM",
    "SET_COMMAND_BLOCK",
    "SET_COMMAND_MINECART",
    "SET_CREATIVE_MODE_SLOT",
    "SET_GAME_RULE",
    "SET_JIGSAW_BLOCK",
    "SET_STRUCTURE_BLOCK",
    "SET_TEST_BLOCK",
    "SIGN_UPDATE",
    "SPECTATOR_ACTION",
    "TELEPORT_TO_ENTITY",
    "TEST_INSTANCE_BLOCK_ACTION",
    "USE_ITEM_ON",
    "USE_ITEM",
    "CUSTOM_CLICK_ACTION",
];

/// Juego, cliente -> servidor, 26.1 y 26.2.
pub static PLAY_SERVERBOUND_26_1: &[&str] = &[
    "ACCEPT_TELEPORTATION",
    "ATTACK",
    "BLOCK_ENTITY_TAG_QUERY",
    "BUNDLE_ITEM_SELECTED",
    "CHANGE_DIFFICULTY",
    "CHANGE_GAME_MODE",
    "CHAT_ACK",
    "CHAT_COMMAND",
    "CHAT_COMMAND_SIGNED",
    "CHAT",
    "CHAT_SESSION_UPDATE",
    "CHUNK_BATCH_RECEIVED",
    "CLIENT_COMMAND",
    "CLIENT_TICK_END",
    "CLIENT_INFORMATION",
    "COMMAND_SUGGESTION",
    "CONFIGURATION_ACKNOWLEDGED",
    "CONTAINER_BUTTON_CLICK",
    "CONTAINER_CLICK",
    "CONTAINER_CLOSE",
    "CONTAINER_SLOT_STATE_CHANGED",
    "COOKIE_RESPONSE",
    "CUSTOM_PAYLOAD",
    "DEBUG_SUBSCRIPTION_REQUEST",
    "EDIT_BOOK",
    "ENTITY_TAG_QUERY",
    "INTERACT",
    "JIGSAW_GENERATE",
    "KEEP_ALIVE",
    "LOCK_DIFFICULTY",
    "MOVE_PLAYER_POS",
    "MOVE_PLAYER_POS_ROT",
    "MOVE_PLAYER_ROT",
    "MOVE_PLAYER_STATUS_ONLY",
    "MOVE_VEHICLE",
    "PADDLE_BOAT",
    "PICK_ITEM_FROM_BLOCK",
    "PICK_ITEM_FROM_ENTITY",
    "PING_REQUEST",
    "PLACE_RECIPE",
    "PLAYER_ABILITIES",
    "PLAYER_ACTION",
    "PLAYER_COMMAND",
    "PLAYER_INPUT",
    "PLAYER_LOADED",
    "PONG",
    "RECIPE_BOOK_CHANGE_SETTINGS",
    "RECIPE_BOOK_SEEN_RECIPE",
    "RENAME_ITEM",
    "RESOURCE_PACK",
    "SEEN_ADVANCEMENTS",
    "SELECT_TRADE",
    "SET_BEACON",
    "SET_CARRIED_ITEM",
    "SET_COMMAND_BLOCK",
    "SET_COMMAND_MINECART",
    "SET_CREATIVE_MODE_SLOT",
    "SET_GAME_RULE",
    "SET_JIGSAW_BLOCK",
    "SET_STRUCTURE_BLOCK",
    "SET_TEST_BLOCK",
    "SIGN_UPDATE",
    "SPECTATE_ENTITY",
    "SWING",
    "TELEPORT_TO_ENTITY",
    "TEST_INSTANCE_BLOCK_ACTION",
    "USE_ITEM_ON",
    "USE_ITEM",
    "CUSTOM_CLICK_ACTION",
];

/// Configuración, servidor -> cliente, 26.3.
pub static CONFIGURATION_CLIENTBOUND_26_3: &[&str] = &[
    "COOKIE_REQUEST",
    "CUSTOM_PAYLOAD",
    "DISCONNECT",
    "FINISH_CONFIGURATION",
    "KEEP_ALIVE",
    "PING",
    "RESET_CHAT",
    "REGISTRY_DATA",
    "RESOURCE_PACK_POP",
    "RESOURCE_PACK_PUSH",
    "POST_EFFECTS",
    "STORE_COOKIE",
    "TRANSFER",
    "UPDATE_ENABLED_FEATURES",
    "UPDATE_TAGS",
    "SELECT_KNOWN_PACKS",
    "CUSTOM_REPORT_DETAILS",
    "SERVER_LINKS",
    "CLEAR_DIALOG",
    "SHOW_DIALOG",
    "CODE_OF_CONDUCT",
];

/// Configuración, servidor -> cliente, de 1.21.9 a 26.2.
pub static CONFIGURATION_CLIENTBOUND_1_21_9: &[&str] = &[
    "COOKIE_REQUEST",
    "CUSTOM_PAYLOAD",
    "DISCONNECT",
    "FINISH_CONFIGURATION",
    "KEEP_ALIVE",
    "PING",
    "RESET_CHAT",
    "REGISTRY_DATA",
    "RESOURCE_PACK_POP",
    "RESOURCE_PACK_PUSH",
    "STORE_COOKIE",
    "TRANSFER",
    "UPDATE_ENABLED_FEATURES",
    "UPDATE_TAGS",
    "SELECT_KNOWN_PACKS",
    "CUSTOM_REPORT_DETAILS",
    "SERVER_LINKS",
    "CLEAR_DIALOG",
    "SHOW_DIALOG",
    "CODE_OF_CONDUCT",
];

/// Configuración, cliente -> servidor: igual de 1.21.9 a 26.3.
pub static CONFIGURATION_SERVERBOUND_1_21_9: &[&str] = &[
    "CLIENT_INFORMATION",
    "COOKIE_RESPONSE",
    "CUSTOM_PAYLOAD",
    "FINISH_CONFIGURATION",
    "KEEP_ALIVE",
    "PONG",
    "RESOURCE_PACK",
    "SELECT_KNOWN_PACKS",
    "CUSTOM_CLICK_ACTION",
    "ACCEPT_CODE_OF_CONDUCT",
];

/// Id de un nombre en una tabla.
pub fn id_of(table: &[&str], name: &str) -> Option<i32> {
    table
        .iter()
        .position(|candidate| *candidate == name)
        .map(|id| id as i32)
}

/// Nombre de un id en una tabla.
pub fn name_of(table: &'static [&'static str], id: i32) -> Option<&'static str> {
    usize::try_from(id)
        .ok()
        .and_then(|id| table.get(id).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_26_3_ids_match_the_ones_the_codec_writes() {
        assert_eq!(id_of(PLAY_CLIENTBOUND_26_3, "SET_HELD_SLOT"), Some(0x6b));
        assert_eq!(
            id_of(PLAY_CLIENTBOUND_26_3, "LEVEL_CHUNK_WITH_LIGHT"),
            Some(0x2e)
        );
        assert_eq!(id_of(PLAY_CLIENTBOUND_26_3, "LOGIN"), Some(0x32));
        assert_eq!(id_of(PLAY_CLIENTBOUND_26_3, "SYSTEM_CHAT"), Some(0x7c));
        assert_eq!(id_of(PLAY_CLIENTBOUND_26_3, "TELEPORT_ENTITY"), Some(0x80));
        assert_eq!(
            id_of(PLAY_CLIENTBOUND_26_3, "ENTITY_POSITION_SYNC"),
            Some(0x23)
        );
        assert_eq!(id_of(PLAY_SERVERBOUND_26_3, "USE_ITEM"), Some(0x43));
        assert_eq!(id_of(PLAY_SERVERBOUND_26_3, "KEEP_ALIVE"), Some(0x1c));
        assert_eq!(
            id_of(CONFIGURATION_CLIENTBOUND_26_3, "SELECT_KNOWN_PACKS"),
            Some(0x0f)
        );
        assert_eq!(
            id_of(CONFIGURATION_SERVERBOUND_1_21_9, "SELECT_KNOWN_PACKS"),
            Some(0x07)
        );
    }

    #[test]
    fn version_26_1_lacks_the_three_newest_clientbound_packets() {
        assert_eq!(PLAY_CLIENTBOUND_26_3.len(), PLAY_CLIENTBOUND_26_1.len() + 3);
        assert_eq!(id_of(PLAY_CLIENTBOUND_26_1, "SWING_ANIMATION"), None);
        assert_eq!(id_of(PLAY_CLIENTBOUND_26_1, "SET_HELD_SLOT"), Some(0x69));
        assert_eq!(
            id_of(CONFIGURATION_CLIENTBOUND_1_21_9, "SELECT_KNOWN_PACKS"),
            Some(0x0e)
        );
        assert_eq!(id_of(PLAY_SERVERBOUND_26_1, "SWING"), Some(63));
        assert_eq!(name_of(PLAY_SERVERBOUND_26_1, 66), Some("USE_ITEM_ON"));
    }
}
