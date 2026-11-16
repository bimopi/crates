use super::game_version::GameVersion;

/// Versión estable de un cliente Java y su número de protocolo de handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JavaClientProtocol {
    pub protocol: i32,
    pub version: &'static str,
}

/// Versiones estables desde 1.21, agrupadas cuando comparten protocolo.
/// La tabla de protocolo se contrasta con el registro público de ViaVersion.
pub const JAVA_CLIENT_PROTOCOLS: &[JavaClientProtocol] = &[
    JavaClientProtocol {
        protocol: 767,
        version: "1.21-1.21.1",
    },
    JavaClientProtocol {
        protocol: 768,
        version: "1.21.2-1.21.3",
    },
    JavaClientProtocol {
        protocol: 769,
        version: "1.21.4",
    },
    JavaClientProtocol {
        protocol: 770,
        version: "1.21.5",
    },
    JavaClientProtocol {
        protocol: 771,
        version: "1.21.6",
    },
    JavaClientProtocol {
        protocol: 772,
        version: "1.21.7-1.21.8",
    },
    JavaClientProtocol {
        protocol: 773,
        version: "1.21.9-1.21.10",
    },
    JavaClientProtocol {
        protocol: 774,
        version: "1.21.11",
    },
    JavaClientProtocol {
        protocol: 775,
        version: "26.1-26.1.2",
    },
    JavaClientProtocol {
        protocol: 776,
        version: "26.2",
    },
    JavaClientProtocol {
        protocol: 777,
        version: "26.3",
    },
];

pub fn by_protocol(protocol: i32) -> Option<&'static JavaClientProtocol> {
    JAVA_CLIENT_PROTOCOLS
        .iter()
        .find(|candidate| candidate.protocol == protocol)
}

/// Ruta de un cliente Java para el perfil de servidor seleccionado.
///
/// `Native` significa que cliente y servidor hablan el mismo protocolo. Los clientes
/// conocidos con otro protocolo no se aceptan hasta que exista una traducción completa
/// de sus paquetes y datos de juego.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JavaClientRoute {
    Native,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsupportedJavaClient {
    pub protocol: i32,
    pub known_version: Option<&'static str>,
}

impl UnsupportedJavaClient {
    pub fn disconnect_reason(self, server: GameVersion) -> String {
        match self.known_version {
            Some(version) => format!(
                "El cliente Java {version} (protocolo {}) no tiene un adaptador de traducción. Este servidor usa {}; actualmente solo se admite Java {} (protocolo {}).",
                self.protocol, server.name, server.name, server.protocol
            ),
            None => format!(
                "El protocolo Java {} no está reconocido ni tiene un adaptador de traducción. Este servidor usa {}; actualmente solo se admite Java {} (protocolo {}).",
                self.protocol, server.name, server.name, server.protocol
            ),
        }
    }
}

/// Selecciona una ruta de conexión sin fingir que un cambio de handshake traduce el juego.
pub fn route_for_server(
    protocol: i32,
    server: GameVersion,
) -> Result<JavaClientRoute, UnsupportedJavaClient> {
    if protocol == server.protocol {
        Ok(JavaClientRoute::Native)
    } else {
        Err(UnsupportedJavaClient {
            protocol,
            known_version: by_protocol(protocol).map(|client| client.version),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_java_protocols_cover_1_21_through_the_current_server_version() {
        assert_eq!(
            by_protocol(767).map(|version| version.version),
            Some("1.21-1.21.1")
        );
        assert_eq!(
            by_protocol(777).map(|version| version.version),
            Some("26.3")
        );
        assert_eq!(by_protocol(766), None);
        assert!(JAVA_CLIENT_PROTOCOLS
            .windows(2)
            .all(|pair| pair[0].protocol < pair[1].protocol));
    }

    #[test]
    fn only_the_exact_server_protocol_uses_the_native_route() {
        assert_eq!(
            route_for_server(777, GameVersion::VANILLA_26_3),
            Ok(JavaClientRoute::Native)
        );
        for protocol in 767..777 {
            let unsupported = route_for_server(protocol, GameVersion::VANILLA_26_3)
                .expect_err("no existen perfiles de traducción para clientes anteriores");
            assert_eq!(unsupported.protocol, protocol);
            assert!(unsupported.known_version.is_some());
            assert!(unsupported
                .disconnect_reason(GameVersion::VANILLA_26_3)
                .contains("no tiene un adaptador de traducción"));
        }
        assert_eq!(
            route_for_server(766, GameVersion::VANILLA_26_3),
            Err(UnsupportedJavaClient {
                protocol: 766,
                known_version: None
            })
        );
    }
}
