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
}
