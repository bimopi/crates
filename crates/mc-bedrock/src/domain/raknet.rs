//! Constantes de RakNet y de la capa de juego de Bedrock.

/// "Magia" que llevan los mensajes sin conexión.
pub const MAGIC: [u8; 16] = [
    0x00, 0xff, 0xff, 0x00, 0xfe, 0xfe, 0xfe, 0xfe, 0xfd, 0xfd, 0xfd, 0xfd, 0x12, 0x34, 0x56, 0x78,
];
/// Versión del protocolo RakNet que usa Bedrock.
pub const RAKNET_PROTOCOL: u8 = 11;

// Mensajes sin conexión.
pub const UNCONNECTED_PING: u8 = 0x01;
pub const UNCONNECTED_PING_OPEN: u8 = 0x02;
pub const UNCONNECTED_PONG: u8 = 0x1c;
pub const OPEN_CONNECTION_REQUEST_1: u8 = 0x05;
pub const OPEN_CONNECTION_REPLY_1: u8 = 0x06;
pub const OPEN_CONNECTION_REQUEST_2: u8 = 0x07;
pub const OPEN_CONNECTION_REPLY_2: u8 = 0x08;
pub const INCOMPATIBLE_PROTOCOL: u8 = 0x19;

// Mensajes dentro de la conexión.
pub const CONNECTED_PING: u8 = 0x00;
pub const CONNECTED_PONG: u8 = 0x03;
pub const CONNECTION_REQUEST: u8 = 0x09;
pub const CONNECTION_REQUEST_ACCEPTED: u8 = 0x10;
pub const NEW_INCOMING_CONNECTION: u8 = 0x13;
pub const DISCONNECTION_NOTIFICATION: u8 = 0x15;
/// Paquete de juego de Bedrock: un lote de paquetes.
pub const GAME_PACKET: u8 = 0xfe;

// Datagramas.
pub const FRAME_SET_FIRST: u8 = 0x80;
pub const FRAME_SET_LAST: u8 = 0x8d;
pub const ACK: u8 = 0xc0;
pub const NACK: u8 = 0xa0;

/// Fiabilidades de RakNet (los 3 bits altos de la cabecera de un marco).
pub const RELIABLE_ORDERED: u8 = 3;

pub fn is_reliable(reliability: u8) -> bool {
    matches!(reliability, 2 | 3 | 4 | 6 | 7)
}

pub fn is_sequenced(reliability: u8) -> bool {
    matches!(reliability, 1 | 4)
}

pub fn is_ordered(reliability: u8) -> bool {
    matches!(reliability, 1 | 3 | 4 | 7)
}

// Paquetes de juego de Bedrock (id de la cabecera, 10 bits).
pub const LOGIN: u32 = 0x01;
pub const PLAY_STATUS: u32 = 0x02;
pub const DISCONNECT: u32 = 0x05;
pub const NETWORK_SETTINGS: u32 = 0x8f;
pub const REQUEST_NETWORK_SETTINGS: u32 = 0xc1;

/// `PlayStatus`: cliente demasiado viejo / servidor demasiado viejo.
pub const PLAY_STATUS_FAILED_CLIENT: i32 = 1;
pub const PLAY_STATUS_FAILED_SERVER: i32 = 2;

/// Compresión de los lotes tras los ajustes de red: zlib sin cabecera (deflate crudo).
pub const COMPRESSION_ZLIB: u8 = 0x00;
pub const COMPRESSION_NONE: u8 = 0xff;
/// Los lotes de este tamaño o más se comprimen.
pub const COMPRESSION_THRESHOLD: u16 = 256;

/// Protocolos de Bedrock con los que se habla. Desde el 649 (1.20.60) el lote lleva el
/// byte del algoritmo de compresión; antes no, y no se intenta.
pub const MIN_BEDROCK_PROTOCOL: i32 = 649;
