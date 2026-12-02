use super::argument_types::{ARGUMENT_TYPES_26_1, ARGUMENT_TYPES_26_2};
use super::generated::{v775, v776};
use super::id_map::IdRuns;
use super::packet_names::{
    CONFIGURATION_CLIENTBOUND_1_21_9, PLAY_CLIENTBOUND_26_1, PLAY_SERVERBOUND_26_1,
};

/// Protocolo del servidor: lo que habla la sesión de `mc-network`.
pub const SERVER_PROTOCOL: i32 = 777;
/// Nombre de la versión del servidor, tal y como va en el paquete conocido `minecraft:core`.
pub const SERVER_VERSION_NAME: &str = "26.3";

/// Protocolos de cliente con traducción completa hacia 26.3, de más nuevo a más viejo.
pub const TRANSLATED_PROTOCOLS: [i32; 2] = [776, 775];

/// Versión Java de un cliente que se traduce. Cada una trae sus tablas de paquetes
/// y de ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JavaTarget {
    /// 26.2 (protocolo 776).
    V26_2,
    /// 26.1 a 26.1.2 (protocolo 775).
    V26_1,
}

/// Tablas de ids de 26.3 hacia una versión de cliente.
pub struct VersionTables {
    pub block_states: &'static IdRuns,
    pub blocks: &'static IdRuns,
    pub items: &'static IdRuns,
    pub entities: &'static IdRuns,
    pub sounds: &'static IdRuns,
    pub menus: &'static IdRuns,
    pub attributes: &'static IdRuns,
    pub items_from_client: &'static IdRuns,
    pub block_states_from_client: &'static IdRuns,
    pub block_state_count: usize,
    /// Registros sincronizados del cliente y sus entradas, ordenadas.
    pub registries: &'static [(&'static str, &'static [&'static str])],
}

static TABLES_776: VersionTables = VersionTables {
    block_states: &v776::BLOCK_STATES,
    blocks: &v776::BLOCKS,
    items: &v776::ITEMS,
    entities: &v776::ENTITIES,
    sounds: &v776::SOUNDS,
    menus: &v776::MENUS,
    attributes: &v776::ATTRIBUTES,
    items_from_client: &v776::ITEMS_FROM_CLIENT,
    block_states_from_client: &v776::BLOCK_STATES_FROM_CLIENT,
    block_state_count: v776::BLOCK_STATE_COUNT,
    registries: v776::REGISTRIES,
};

static TABLES_775: VersionTables = VersionTables {
    block_states: &v775::BLOCK_STATES,
    blocks: &v775::BLOCKS,
    items: &v775::ITEMS,
    entities: &v775::ENTITIES,
    sounds: &v775::SOUNDS,
    menus: &v775::MENUS,
    attributes: &v775::ATTRIBUTES,
    items_from_client: &v775::ITEMS_FROM_CLIENT,
    block_states_from_client: &v775::BLOCK_STATES_FROM_CLIENT,
    block_state_count: v775::BLOCK_STATE_COUNT,
    registries: v775::REGISTRIES,
};

impl JavaTarget {
    pub fn from_protocol(protocol: i32) -> Option<Self> {
        match protocol {
            776 => Some(Self::V26_2),
            775 => Some(Self::V26_1),
            _ => None,
        }
    }

    pub fn protocol(self) -> i32 {
        match self {
            Self::V26_2 => 776,
            Self::V26_1 => 775,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::V26_2 => "26.2",
            Self::V26_1 => "26.1",
        }
    }

    /// Versiones del paquete `minecraft:core` que puede traer un cliente de este
    /// protocolo. Cada parche lleva la suya, así que se ofrecen todas y el cliente
    /// acepta la que tiene.
    pub fn known_pack_versions(self) -> &'static [&'static str] {
        match self {
            Self::V26_2 => &["26.2"],
            Self::V26_1 => &["26.1", "26.1.1", "26.1.2"],
        }
    }

    /// Orden de `command_argument_type` en este cliente.
    pub fn argument_types(self) -> &'static [&'static str] {
        match self {
            Self::V26_2 => ARGUMENT_TYPES_26_2,
            Self::V26_1 => ARGUMENT_TYPES_26_1,
        }
    }

    pub fn tables(self) -> &'static VersionTables {
        match self {
            Self::V26_2 => &TABLES_776,
            Self::V26_1 => &TABLES_775,
        }
    }

    pub fn play_clientbound(self) -> &'static [&'static str] {
        PLAY_CLIENTBOUND_26_1
    }

    pub fn play_serverbound(self) -> &'static [&'static str] {
        PLAY_SERVERBOUND_26_1
    }

    pub fn configuration_clientbound(self) -> &'static [&'static str] {
        CONFIGURATION_CLIENTBOUND_1_21_9
    }

    /// 26.2 añadió el id de sesión al final de `LOGIN_FINISHED`.
    pub fn login_finished_has_session_id(self) -> bool {
        self == Self::V26_2
    }

    /// 26.2 añadió un booleano tras el nivel del mar en `LOGIN`.
    pub fn login_has_extra_flag(self) -> bool {
        self == Self::V26_2
    }
}

/// Bits de la paleta global de un registro de `count` entradas: techo de log2.
pub fn global_bits(count: usize) -> u32 {
    let mut bits = 0;
    while (1usize << bits) < count {
        bits += 1;
    }
    bits.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_translated_protocol_has_a_target() {
        for protocol in TRANSLATED_PROTOCOLS {
            let target = JavaTarget::from_protocol(protocol).unwrap();
            assert_eq!(target.protocol(), protocol);
            assert!(!target.tables().registries.is_empty());
        }
        assert_eq!(JavaTarget::from_protocol(777), None);
        assert_eq!(JavaTarget::from_protocol(774), None);
    }

    #[test]
    fn global_palette_bits_follow_the_registry_size() {
        assert_eq!(global_bits(35_723), 16);
        assert_eq!(global_bits(67), 7);
        assert_eq!(global_bits(64), 6);
    }

    #[test]
    fn common_blocks_keep_their_meaning_in_older_clients() {
        // Aire, piedra, hierba y agua existen en todas: su id puede cambiar, pero
        // la vuelta debe dar el mismo estado de 26.3.
        for target in [JavaTarget::V26_2, JavaTarget::V26_1] {
            let tables = target.tables();
            assert_eq!(tables.block_states.map(0), Some(0));
            for state in [1, 9, 89] {
                let old = tables.block_states.map(state).unwrap();
                assert_eq!(tables.block_states_from_client.map(old), Some(state));
            }
        }
    }
}
