//! Paquetes de juego de Bedrock (id de 10 bits + cuerpo) que salen hacia el cliente.
//!
//! Los ids y el orden de campos siguen el esquema público del protocolo 2225 (Bedrock
//! 1.26.60-1.26.62); los número salen de `work/axolotl-upstream` (valentine_gen,
//! protocolo 2193 de 1.26.51, misma tanda de paquetes). El runtime id de bloque lo pone
//! `domain::blocks`, nunca el id de estado Java.

use mc_network::domain::flat_world::MIN_Y;
use mc_network::domain::{ItemStack, Uuid};

use crate::domain::blocks::{self, BlockMap};

use super::bytes::{put_string, put_var_i32, put_var_u32};
use super::game::GamePacket;

/// Ids de paquete de Bedrock 2225.
pub mod ids {
    pub const PLAY_STATUS: u32 = 2;
    pub const DISCONNECT: u32 = 5;
    pub const RESOURCE_PACKS_INFO: u32 = 6;
    pub const RESOURCE_PACK_STACK: u32 = 7;
    pub const RESOURCE_PACK_CLIENT_RESPONSE: u32 = 8;
    pub const TEXT: u32 = 9;
    pub const SET_TIME: u32 = 10;
    pub const START_GAME: u32 = 11;
    pub const ADD_PLAYER: u32 = 12;
    pub const ADD_ACTOR: u32 = 13;
    pub const ADD_ITEM_ACTOR: u32 = 15;
    pub const MOVE_ACTOR_ABSOLUTE: u32 = 18;
    pub const REMOVE_ACTOR: u32 = 14;
    pub const MOVE_PLAYER: u32 = 19;
    pub const UPDATE_BLOCK: u32 = 21;
    pub const INVENTORY_TRANSACTION: u32 = 30;
    pub const MOB_EQUIPMENT: u32 = 31;
    pub const CONTAINER_OPEN: u32 = 46;
    pub const CONTAINER_CLOSE: u32 = 47;
    pub const INTERACT: u32 = 33;
    pub const PLAYER_ACTION: u32 = 36;
    pub const SET_HEALTH: u32 = 42;
    pub const PLAYER_HOTBAR: u32 = 48;
    pub const INVENTORY_CONTENT: u32 = 49;
    pub const INVENTORY_SLOT: u32 = 50;
    pub const SET_PLAYER_GAME_TYPE: u32 = 62;
    pub const ITEM_STACK_REQUEST: u32 = 147;
    pub const ITEM_STACK_RESPONSE: u32 = 148;
    pub const LEVEL_CHUNK: u32 = 58;
    pub const PLAYER_LIST: u32 = 63;
    pub const REQUEST_CHUNK_RADIUS: u32 = 69;
    pub const CHUNK_RADIUS_UPDATED: u32 = 70;
    pub const COMMAND_REQUEST: u32 = 77;
    pub const SET_LOCAL_PLAYER_AS_INITIALIZED: u32 = 113;
    pub const PLAYER_AUTH_INPUT: u32 = 144;
    pub const CLIENT_CACHE_STATUS: u32 = 129;
    /// Aviso del cliente al entrar o salir de una pantalla de carga; no pide nada al servidor.
    pub const LOADING_SCREEN: u32 = 312;
    pub const PACKET_VIOLATION_WARNING: u32 = 156;
    pub const ITEM_REGISTRY: u32 = 162;
    pub const NETWORK_CHUNK_PUBLISHER_UPDATE: u32 = 121;
    pub const JIGSAW_STRUCTURE_DATA: u32 = 313;
    pub const VOXEL_SHAPES: u32 = 337;
}

/// `PlayStatus` de aparición: el cliente sale de la pantalla de carga.
const PLAY_STATUS_PLAYER_SPAWN: i32 = 3;

/// Versión de plantilla que manda BDS cuando el mundo no sale de una plantilla.
///
/// Desde el cliente 26.50 ese campo es un `SemVersion`. Una cadena vacía no se
/// puede leer y el cliente corta la conexión (aviso de paquete mal formado).
const NO_WORLD_TEMPLATE_VERSION: &str = "0.0.0";

/// NBT de red de `JigsawStructureData` sin estructuras: compuesto raíz y cuatro
/// listas de compuestos vacías (`jigsaws`, `processors`, `structure_sets`,
/// `template_pools`). Sin este paquete, antes de `StartGame`, el cliente 26.x
/// se va con «Missing structure data from server».
const EMPTY_JIGSAW_STRUCTURES: &[u8] = &[
    0x0a, 0x00, // compuesto raíz, nombre vacío
    0x09, 0x07, b'j', b'i', b'g', b's', b'a', b'w', b's', 0x0a, 0x00, //
    0x09, 0x0a, b'p', b'r', b'o', b'c', b'e', b's', b's', b'o', b'r', b's', 0x0a, 0x00, //
    0x09, 0x0e, b's', b't', b'r', b'u', b'c', b't', b'u', b'r', b'e', b'_', b's', b'e', b't', b's',
    0x0a, 0x00, //
    0x09, 0x0e, b't', b'e', b'm', b'p', b'l', b'a', b't', b'e', b'_', b'p', b'o', b'o', b'l', b's',
    0x0a, 0x00, //
    0x00,
];

/// Versión del subchunk que entiende el cliente 26.62.
const SUBCHUNK_VERSION: u8 = 9;
/// Java usa los pies; Bedrock usa esta altura para StartGame, MovePlayer y el input propio.
pub(super) const PLAYER_POSITION_OFFSET: f64 = 1.62001;
const UNKNOWN_BUILD_PLATFORM: i32 = -1;

/// Lo que el cliente 2225 necesita para salir de la pantalla de carga.
pub struct StartInfo {
    pub entity_id: i64,
    /// Modo ya en el enumerado de Bedrock: 0 supervivencia, 1 creativo, 2 aventura, 6 espectador.
    pub game_mode: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub seed: i64,
    pub level_name: String,
    pub difficulty: i32,
    pub spawn: (i32, i32, i32),
    pub time: i64,
    pub view_distance: i32,
}

/// `ResourcePacksInfo` sin packs ni scripts.
pub fn resource_packs_info() -> GamePacket {
    let mut body = Vec::new();
    body.extend_from_slice(&[0, 0, 0, 0]); // requeridos, addon, scripts, visuals
    body.extend_from_slice(&[0; 16]); // world template uuid
    put_string(&mut body, NO_WORLD_TEMPLATE_VERSION);
    put_var_u32(&mut body, 0); // sin packs
    GamePacket {
        id: ids::RESOURCE_PACKS_INFO,
        body,
    }
}

/// `ResourcePackStack` con pila vacía.
pub fn resource_pack_stack() -> GamePacket {
    let mut body = Vec::new();
    body.push(0); // texture pack required
    put_var_u32(&mut body, 0); // sin packs de texturas
    put_string(&mut body, "1.26.62");
    body.extend_from_slice(&0u32.to_le_bytes()); // experimentos: 0 toggles
    body.push(0); // experiments ever toggled
    body.push(0); // sin packs de editor
    GamePacket {
        id: ids::RESOURCE_PACK_STACK,
        body,
    }
}

/// `StartGame`: el mundo y el jugador.
pub fn start_game(info: &StartInfo) -> GamePacket {
    let mut body = Vec::new();
    put_zigzag64(&mut body, info.entity_id); // entity unique id
    put_var_u64(&mut body, info.entity_id as u64); // runtime id
    put_zigzag32(&mut body, info.game_mode);
    put_vec3(&mut body, info.x, info.y + PLAYER_POSITION_OFFSET, info.z);
    put_vec2(&mut body, info.pitch, info.yaw); // rotación: x = pitch, y = yaw
    level_settings(&mut body, info);
    put_string(&mut body, ""); // level id
    put_string(&mut body, &info.level_name);
    put_string(&mut body, ""); // template content identity
    body.push(0); // is trial
    put_zigzag32(&mut body, 0); // rewind history size
    body.push(1); // server authoritative block breaking
    body.extend_from_slice(&(info.time.max(0) as u64).to_le_bytes()); // level current time
    put_zigzag32(&mut body, 0); // enchantment seed
    put_var_u32(&mut body, 0); // sin definiciones de bloque propias
    put_string(&mut body, ""); // multiplayer correlation id
    body.push(1); // item stack net manager
    put_string(&mut body, "1.26.62"); // server version
    body.extend_from_slice(&[0x0a, 0x00, 0x00]); // NBT de propiedades del jugador (compuesto vacío)
    body.extend_from_slice(&0u64.to_le_bytes()); // checksum del registro de bloques
    body.extend_from_slice(&[0; 16]); // world template id
    body.push(0); // sin generación en el cliente
    body.push(1); // ids de red: hashes canónicos de los estados Bedrock
    body.push(0); // network permissions
    body.push(0); // sin join info opcional
    for _ in 0..4 {
        put_string(&mut body, ""); // social events telemetry data
    }
    GamePacket {
        id: ids::START_GAME,
        body,
    }
}

/// Va inmediatamente después de `StartGame`. Algunos clientes móviles se cierran
/// si el registro vanilla no está completo cuando crean el primer actor remoto.
pub(super) fn item_registry() -> GamePacket {
    GamePacket {
        id: ids::ITEM_REGISTRY,
        body: include_bytes!("../domain/items_2225.bin").to_vec(),
    }
}

/// `LevelSettings` dentro de `StartGame`.
fn level_settings(body: &mut Vec<u8>, info: &StartInfo) {
    body.extend_from_slice(&(info.seed as u64).to_le_bytes()); // seed
    body.extend_from_slice(&0i16.to_le_bytes()); // spawn biome type (I16LE)
    put_string(body, ""); // user defined biome name
    put_zigzag32(body, 0); // dimension del spawn: overworld
    put_zigzag32(body, 1); // generador infinito
    put_zigzag32(body, info.game_mode);
    body.push(0); // hardcore
    put_zigzag32(body, info.difficulty); // dificultad
    put_zigzag32(body, info.spawn.0);
    put_zigzag32(body, info.spawn.1);
    put_zigzag32(body, info.spawn.2);
    body.push(1); // logros desactivados
    put_zigzag32(body, 0); // editor world type
    body.push(0); // creado en el editor
    body.push(0); // exportado del editor
                  // Protocolo 2225: int8 justo antes de parar el ciclo del día. 0 = mundo legado.
                  // Sin este byte el cliente lee la distancia de visión como permiso y cierra.
    body.push(0);
    put_zigzag32(body, 0); // day cycle stop time
    put_var_u32(body, 0); // education edition offer (VarUInt)
    body.push(0); // education features
    put_string(body, ""); // education product id
    put_f32(body, 0.0); // rain level
    put_f32(body, 0.0); // lightning level
    body.push(1); // plataforma bloqueada confirmada
    body.push(1); // intención multijugador
    body.push(0); // intención de difusión LAN
    put_zigzag32(body, 0); // xbox live broadcast
    put_zigzag32(body, 0); // platform broadcast
    body.push(1); // comandos
    body.push(0); // packs de textura requeridos
    put_var_u32(body, 0); // sin reglas de juego: las de por defecto
    body.extend_from_slice(&0u32.to_le_bytes()); // experimentos: 0 toggles
    body.push(0); // experiments ever toggled
    body.push(0); // bonus chest
    body.push(0); // start with map
    body.push(1); // permisos de jugador: miembro (I8)
    body.extend_from_slice(&info.view_distance.to_le_bytes()); // chunk tick range
    body.push(0); // behavior pack bloqueado
    body.push(0); // resource pack bloqueado
    body.push(0); // de plantilla bloqueada
    body.push(0); // solo gamertags de MSA
    body.push(0); // de plantilla de mundo
    body.push(0); // opción de plantilla bloqueada
    body.push(0); // solo aldeanos v1
    body.push(0); // persona desactivada
    body.push(0); // skins personalizadas desactivadas
    body.push(0); // emote chat silenciado
    put_string(body, "1.26.62"); // base game version
    body.extend_from_slice(&0i32.to_le_bytes()); // ancho limitado
    body.extend_from_slice(&0i32.to_le_bytes()); // profundidad limitada
    body.push(0); // tipo de Nether
    put_string(body, ""); // edu shared uri: nombre
    put_string(body, ""); // edu shared uri: enlace
    body.push(0); // sin override experimental opcional
    body.push(0); // restricción de chat (U8)
    body.push(0); // interacciones desactivadas
    put_zigzag32(body, 0); // política de conexión del editor
    body.push(0); // drops anónimos del editor
}

/// `LevelChunk` con los subchunks y los biomas. El payload clásico: versiones y
/// almacenamientos de cada sección, los biomas paletizados y el contador de borde.
pub fn level_chunk(x: i32, z: i32, states: &[i32], biome: u32, map: &BlockMap) -> GamePacket {
    let storages = blocks::subchunks(states, map);
    let mut payload = Vec::new();
    for (index, storage) in storages.iter().enumerate() {
        payload.push(SUBCHUNK_VERSION);
        payload.push(1); // una capa
        payload.push(subchunk_y_index(index) as u8);
        payload.extend_from_slice(storage);
    }
    for _ in 0..storages.len() {
        // Un bioma de un solo valor por sección: cabecera de red y el id de Bedrock.
        payload.push(0x01);
        put_zigzag32(&mut payload, biome as i32);
    }
    payload.push(0); // sin bloques de borde

    let mut body = Vec::new();
    put_zigzag32(&mut body, x);
    put_zigzag32(&mut body, z);
    put_zigzag32(&mut body, 0); // dimensión: overworld
    put_var_u32(&mut body, storages.len() as u32); // cuántos subchunks
    body.push(0); // sin límite de subchunk opcional
    body.push(0); // sin caché de blobs
    put_var_u32(&mut body, 0); // sin metadatos de caché
    put_var_u32(&mut body, payload.len() as u32);
    body.extend_from_slice(&payload);
    // Bedrock 26.60 añadió ClientBiomeUpdate después del payload length-prefixed.
    // Referencia: gophertunnel 8c30047 (soporte 1.26.60), LevelChunk.Marshal.
    body.push(0); // no forzar la actualización de biomas del cliente
    GamePacket {
        id: ids::LEVEL_CHUNK,
        body,
    }
}

/// Índice Y absoluto, en secciones de 16 bloques, de la sección `index` del chunk. La
/// sección 0 empieza en `MIN_Y`: -4 en el overworld.
fn subchunk_y_index(index: usize) -> i8 {
    ((MIN_Y >> 4) + index as i32) as i8
}

/// `UpdateBlock` de una sola capa (romper o colocar).
pub fn update_block(position: (i32, i32, i32), runtime_id: u32) -> GamePacket {
    let mut body = Vec::new();
    put_zigzag32(&mut body, position.0);
    put_zigzag32(&mut body, position.1);
    put_zigzag32(&mut body, position.2);
    put_var_u32(&mut body, runtime_id);
    put_var_u32(&mut body, 0b0011); // avisar a vecinos y a la red
    put_var_u32(&mut body, 0); // capa 0
    GamePacket {
        id: ids::UPDATE_BLOCK,
        body,
    }
}

/// `MovePlayer` de una entidad (el jugador propio al teletransportar, u otros).
pub fn move_player(
    entity_id: i64,
    (x, y, z): (f64, f64, f64),
    (yaw, pitch, head_yaw): (f32, f32, f32),
    mode: i32,
    on_ground: bool,
) -> GamePacket {
    let mut body = Vec::new();
    put_var_u64(&mut body, entity_id as u64);
    put_vec3(&mut body, x, y + PLAYER_POSITION_OFFSET, z);
    put_vec2(&mut body, pitch, yaw); // rotación: x = pitch, y = yaw
    put_f32(&mut body, head_yaw);
    body.push(mode as u8); // posición: modo (U8)
    body.push(u8::from(on_ground));
    put_var_u64(&mut body, 0); // sin montura
    body.push(u8::from(mode == 2));
    if mode == 2 {
        body.extend_from_slice(&0i32.to_le_bytes()); // causa desconocida
        body.extend_from_slice(&0i32.to_le_bytes()); // sin actor de origen
    }
    put_var_u64(&mut body, 0); // tick
    GamePacket {
        id: ids::MOVE_PLAYER,
        body,
    }
}

/// Bedrock 2225 escribe las dos mitades del UUID en little-endian (no intercambia mitades).
fn player_uuid(body: &mut Vec<u8>, uuid: Uuid) {
    for half in uuid.to_be_bytes().chunks_exact(8) {
        body.extend(half.iter().rev());
    }
}

/// `PlayerList` de una entrada. El cliente necesita su skin antes de leer `AddPlayer`.
pub(super) fn player_list_add(id: i64, uuid: Uuid, name: &str) -> GamePacket {
    let mut body = vec![1, 1, 0]; // una entrada, unión Add (1), acción antigua Add (0)
    player_uuid(&mut body, uuid);
    put_zigzag64(&mut body, id);
    put_string(&mut body, name);
    body.extend_from_slice(&[0; 3]); // XUID, PlayFabID, chat de plataforma
    body.extend_from_slice(&UNKNOWN_BUILD_PLATFORM.to_le_bytes());
    fallback_skin(&mut body);
    body.extend_from_slice(&[0; 3]); // profesor, anfitrión y subcliente
    body.extend_from_slice(&[255; 4]); // color ARGB de la lista
    GamePacket {
        id: ids::PLAYER_LIST,
        body,
    }
}

fn fallback_skin(out: &mut Vec<u8>) {
    put_string(out, "crate.default");
    put_string(
        out,
        r#"{"geometry":{"default":"geometry.humanoid.custom"}}"#,
    );
    out.extend_from_slice(&64u32.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    put_var_u32(out, 64 * 32 * 4);
    for y in 0..32 {
        for x in 0..64 {
            // Textura RGBA clásica: cabeza, pantalones, camiseta y brazos.
            let rgba = match (x, y) {
                (9 | 14, 10) => [48, 57, 106, 255],
                (0..=31, 0..=8) => [76, 51, 38, 255],
                (0..=31, 9..=15) => [182, 141, 115, 255],
                (0..=15, 16..=31) => [53, 62, 102, 255],
                (16..=39, 16..=31) | (40..=55, 16..=19) => [34, 132, 119, 255],
                (40..=55, 20..=31) => [182, 141, 115, 255],
                _ => [0; 4], // segunda capa (sombrero) y texels no usados
            };
            out.extend_from_slice(&rgba);
        }
    }
    out.extend_from_slice(&[0; 10]); // animaciones y dimensiones/datos de la capa vacía
    put_string(out, "{}"); // geometría JSON vacía: usa la geometría del resource patch
    out.extend_from_slice(&[0; 3]); // versión del motor, animación y cape ID
    put_string(out, "crate.default"); // full ID
    out.push(1); // brazos anchos
    out.extend_from_slice(&[115, 141, 182, 255]); // color de piel ARGB en little-endian
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 1]); // sin piezas/tintes, cinco banderas (override sí)
    put_string(out, "true"); // skin de reserva generada por el servidor
    out.push(0); // profile hash
}

/// `AddPlayer` usa coordenadas de los pies (a diferencia de `MovePlayer`).
/// Campos contrastados con gophertunnel 8c30047 (protocolo 2225).
pub(super) fn add_player(
    id: i64,
    uuid: Uuid,
    name: &str,
    (x, y, z): (f64, f64, f64),
    (yaw, pitch, head_yaw): (f32, f32, f32),
    game_mode: i32,
) -> GamePacket {
    let mut body = Vec::new();
    player_uuid(&mut body, uuid);
    put_string(&mut body, name);
    put_var_u64(&mut body, id as u64);
    body.push(0); // sin chat de plataforma
    put_vec3(&mut body, x, y, z);
    put_vec3(&mut body, 0.0, 0.0, 0.0);
    put_vec2(&mut body, pitch, yaw);
    put_f32(&mut body, head_yaw);
    body.extend_from_slice(&[0; 8]); // ItemInstance vacío
    put_var_i32(&mut body, if game_mode == 3 { 6 } else { game_mode }); // espectador Bedrock = 6
    body.extend_from_slice(&[0, 0, 0]); // metadatos, propiedades enteras y de coma flotante
    body.extend_from_slice(&id.to_le_bytes()); // AbilityData: unique id fijo
    body.extend_from_slice(&[1, 0, 1]); // miembro, sin comandos, una capa
    body.extend_from_slice(&1u16.to_le_bytes()); // capa base
    let base: u32 = 0x3f | (1 << 13) | (1 << 14) | (1 << 19); // interacción y velocidades
    body.extend_from_slice(&base.to_le_bytes());
    body.extend_from_slice(&base.to_le_bytes());
    for speed in [0.05, 1.0, 0.1] {
        put_f32(&mut body, speed);
    }
    body.extend_from_slice(&[0; 3]); // enlaces, PassengerOfBlock opcional y dispositivo
    body.extend_from_slice(&UNKNOWN_BUILD_PLATFORM.to_le_bytes());
    GamePacket {
        id: ids::ADD_PLAYER,
        body,
    }
}

pub(super) fn remove_actor(id: i64) -> GamePacket {
    let mut actor = Vec::new();
    put_zigzag64(&mut actor, id);
    GamePacket {
        id: ids::REMOVE_ACTOR,
        body: actor,
    }
}

pub(super) fn remove_player(id: i64, uuid: Uuid) -> [GamePacket; 2] {
    let mut list = vec![1, 0, 1]; // una entrada, unión Remove (0), acción antigua Remove (1)
    player_uuid(&mut list, uuid);
    [
        remove_actor(id),
        GamePacket {
            id: ids::PLAYER_LIST,
            body: list,
        },
    ]
}

/// Java 3 (espectador) es 6 en Bedrock. El resto coincide: 0, 1 y 2.
pub(super) fn bedrock_game_mode(java_mode: i32) -> i32 {
    if java_mode == 3 {
        6
    } else {
        java_mode
    }
}

/// Descriptor de objeto de 2225. Vacío son ocho ceros. El id es el de `items_2225`, nunca el de Java.
pub(super) fn write_item(body: &mut Vec<u8>, stack: ItemStack, map: &BlockMap) {
    let network = if stack.is_empty() {
        None
    } else {
        crate::domain::items::network_id(stack.item_id).filter(|id| *id != 0)
    };
    let Some(network) = network else {
        body.extend_from_slice(&[0; 8]);
        return;
    };
    let count = u16::try_from(stack.count).unwrap_or(u16::MAX);
    body.extend_from_slice(&network.to_le_bytes());
    body.extend_from_slice(&count.to_le_bytes());
    put_var_u32(body, 0); // aux
    body.push(0); // sin id de red opcional
    let runtime = mc_network::domain::block_items::state_for_item(stack.item_id)
        .map(|state| map.runtime_id(state))
        .unwrap_or(0);
    put_var_u32(body, runtime);
    put_var_u32(body, 0); // sin datos de usuario
}

/// `InventoryContent`. Tras las ranuras va el nombre de contenedor (un byte, 0) sin id dinámico
/// y el objeto de almacenamiento vacío. Un varint ahí desalinea el paquete y el cliente lo rechaza.
pub(super) fn inventory_content(window: u32, slots: &[ItemStack], map: &BlockMap) -> GamePacket {
    let mut body = Vec::new();
    put_var_u32(&mut body, window);
    put_var_u32(&mut body, slots.len() as u32);
    for stack in slots {
        write_item(&mut body, *stack, map);
    }
    body.push(0); // AnvilInput: el nombre que acepta la ventana del propio jugador
    body.push(0); // sin id dinámico
    body.extend_from_slice(&[0; 8]);
    GamePacket {
        id: ids::INVENTORY_CONTENT,
        body,
    }
}

/// `ContainerOpen`. El tipo 0 es un cofre (el nombre `LevelEntity` es otro enumerado, el 7,
/// y no va aquí). El actor −1 es un bloque, no una entidad.
pub(super) fn container_open(window: u8, kind: u8, (x, y, z): (i32, i32, i32)) -> GamePacket {
    let mut body = vec![window, kind];
    put_zigzag32(&mut body, x);
    put_zigzag32(&mut body, y);
    put_zigzag32(&mut body, z);
    put_zigzag64(&mut body, -1);
    GamePacket {
        id: ids::CONTAINER_OPEN,
        body,
    }
}

/// `ContainerClose`. Al cerrar, el tipo que espera el cliente es −9 (`NONE`).
pub(super) fn container_close(window: u8, kind: u8, server: bool) -> GamePacket {
    GamePacket {
        id: ids::CONTAINER_CLOSE,
        body: vec![window, kind, u8::from(server)],
    }
}

/// `InventorySlot` de una ventana ya abierta. Sin nombre de contenedor ni objeto de almacenamiento:
/// la ventana la elige `window`, igual que en `InventoryContent`.
pub(super) fn inventory_slot(
    window: u8,
    slot: u32,
    stack: ItemStack,
    map: &BlockMap,
) -> GamePacket {
    let mut body = vec![window];
    put_var_u32(&mut body, slot);
    body.push(0);
    body.push(0);
    write_item(&mut body, stack, map);
    GamePacket {
        id: ids::INVENTORY_SLOT,
        body,
    }
}

/// Una casilla tocada por un `ItemStackRequest`, en la respuesta.
pub(super) struct StackSlot {
    pub slot: u8,
    pub amount: u8,
    pub net_id: Option<i32>,
}

/// Contenedor tocado, en el orden en que lo nombró el cliente.
pub(super) struct StackContainer {
    pub container: u8,
    pub slots: Vec<StackSlot>,
}

/// `ItemStackResponse`. `ok` falso no lleva contenedores: el cliente deshace la predicción.
pub(super) fn item_stack_response(
    request_id: i32,
    ok: bool,
    containers: &[StackContainer],
) -> GamePacket {
    let mut body = Vec::new();
    put_var_u32(&mut body, 1);
    body.push(u8::from(!ok));
    put_zigzag32(&mut body, request_id);
    if ok {
        body.push(1);
        put_var_u32(&mut body, containers.len() as u32);
        for container in containers {
            body.push(container.container);
            body.push(0);
            put_var_u32(&mut body, container.slots.len() as u32);
            for slot in &container.slots {
                body.push(slot.slot);
                body.push(slot.slot);
                body.push(slot.amount);
                match slot.net_id {
                    Some(id) => {
                        body.push(1);
                        put_zigzag32(&mut body, id);
                    }
                    None => body.push(0),
                }
                body.extend_from_slice(&[0, 0, 0]);
            }
        }
    } else {
        body.push(0);
    }
    GamePacket {
        id: ids::ITEM_STACK_RESPONSE,
        body,
    }
}

/// `PlayerHotbar`: la ranura seleccionada de la ventana 0.
pub(super) fn player_hotbar(slot: u32) -> GamePacket {
    let mut body = Vec::new();
    put_var_u32(&mut body, slot);
    body.push(0); // contenedor del inventario
    body.push(1); // seleccionar la ranura
    GamePacket {
        id: ids::PLAYER_HOTBAR,
        body,
    }
}

/// `MobEquipment` de la mano del jugador.
pub(super) fn mob_equipment(
    runtime_id: u64,
    stack: ItemStack,
    slot: u8,
    selected: u8,
    map: &BlockMap,
) -> GamePacket {
    let mut body = Vec::new();
    put_var_u64(&mut body, runtime_id);
    write_item(&mut body, stack, map);
    body.push(slot);
    body.push(selected);
    body.push(0);
    GamePacket {
        id: ids::MOB_EQUIPMENT,
        body,
    }
}

/// `SetHealth`: un zigzag. 20 es la vida llena.
pub(super) fn set_health(health: i32) -> GamePacket {
    let mut body = Vec::new();
    put_zigzag32(&mut body, health);
    GamePacket {
        id: ids::SET_HEALTH,
        body,
    }
}

/// `SetPlayerGameType`. `mode` ya está en el enumerado de Bedrock.
pub(super) fn set_player_game_type(mode: i32) -> GamePacket {
    let mut body = Vec::new();
    put_zigzag32(&mut body, mode);
    GamePacket {
        id: ids::SET_PLAYER_GAME_TYPE,
        body,
    }
}

/// `AddActor`. Los pies, sin el desplazamiento del jugador. Sin atributos ni metadatos.
pub(super) fn add_actor(
    id: i64,
    actor_type: &str,
    (x, y, z): (f64, f64, f64),
    (yaw, pitch, head_yaw): (f32, f32, f32),
) -> GamePacket {
    let mut body = Vec::new();
    put_zigzag64(&mut body, id);
    put_var_u64(&mut body, id as u64);
    put_string(&mut body, &format!("minecraft:{actor_type}"));
    put_vec3(&mut body, x, y, z);
    put_vec3(&mut body, 0.0, 0.0, 0.0);
    put_vec2(&mut body, pitch, yaw);
    put_f32(&mut body, head_yaw);
    put_f32(&mut body, yaw);
    put_var_u32(&mut body, 0); // atributos
    put_var_u32(&mut body, 0); // metadatos
    put_var_u32(&mut body, 0); // propiedades enteras
    put_var_u32(&mut body, 0); // propiedades de coma flotante
    put_var_u32(&mut body, 0); // enlaces
    GamePacket {
        id: ids::ADD_ACTOR,
        body,
    }
}

/// `AddItemActor`. El objeto va en el descriptor; sin metadatos.
pub(super) fn add_item_actor(
    id: i64,
    stack: ItemStack,
    (x, y, z): (f64, f64, f64),
    map: &BlockMap,
) -> GamePacket {
    let mut body = Vec::new();
    put_zigzag64(&mut body, id);
    put_var_u64(&mut body, id as u64);
    write_item(&mut body, stack, map);
    put_vec3(&mut body, x, y, z);
    put_vec3(&mut body, 0.0, 0.0, 0.0);
    put_var_u32(&mut body, 0);
    body.push(0); // no sale de una caña
    GamePacket {
        id: ids::ADD_ITEM_ACTOR,
        body,
    }
}

/// `MoveActorAbsolute` para criaturas y objetos. El bit 0x01 es «en el suelo».
/// La posición es la de los pies: el desplazamiento de 1.62 es solo de `MovePlayer`.
pub(super) fn move_actor_absolute(
    id: i64,
    (x, y, z): (f64, f64, f64),
    (yaw, pitch, head_yaw): (f32, f32, f32),
    on_ground: bool,
) -> GamePacket {
    let mut body = Vec::new();
    put_var_u64(&mut body, id as u64);
    body.push(u8::from(on_ground));
    put_vec3(&mut body, x, y, z);
    body.push(angle_byte(pitch));
    body.push(angle_byte(yaw));
    body.push(angle_byte(head_yaw));
    GamePacket {
        id: ids::MOVE_ACTOR_ABSOLUTE,
        body,
    }
}

fn angle_byte(degrees: f32) -> u8 {
    (degrees.rem_euclid(360.0) * 256.0 / 360.0) as u8
}

/// Mensaje de chat plano mostrado por Bedrock.
pub fn raw_text(text: &str) -> GamePacket {
    let mut body = vec![0, 0, 0]; // sin traducción, categoría mensaje solo, tipo Raw
    put_string(&mut body, text);
    body.extend_from_slice(&[0, 0, 0]); // XUID, plataforma y texto filtrado ausentes
    GamePacket {
        id: ids::TEXT,
        body,
    }
}

/// `SetTime` con el total de ticks.
pub fn set_time(time: i64) -> GamePacket {
    let mut body = Vec::new();
    put_zigzag32(&mut body, time as i32);
    GamePacket {
        id: ids::SET_TIME,
        body,
    }
}

/// `JigsawStructureData` vacío. Va delante de `StartGame`.
pub fn jigsaw_structure_data() -> GamePacket {
    GamePacket {
        id: ids::JIGSAW_STRUCTURE_DATA,
        body: EMPTY_JIGSAW_STRUCTURES.to_vec(),
    }
}

/// `VoxelShapes` sin formas. Va delante de `StartGame`, como lo manda BDS.
pub fn voxel_shapes() -> GamePacket {
    let mut body = Vec::new();
    put_var_u32(&mut body, 0); // sin formas
    put_var_u32(&mut body, 0); // sin nombres
    body.extend_from_slice(&0u16.to_le_bytes()); // sin formas propias
    GamePacket {
        id: ids::VOXEL_SHAPES,
        body,
    }
}

/// `NetworkChunkPublisherUpdate`: sin este paquete el cliente no muestra los chunks.
pub fn network_chunk_publisher_update(position: (i32, i32, i32), radius_blocks: u32) -> GamePacket {
    let mut body = Vec::new();
    put_zigzag32(&mut body, position.0);
    put_zigzag32(&mut body, position.1);
    put_zigzag32(&mut body, position.2);
    put_var_u32(&mut body, radius_blocks);
    body.extend_from_slice(&0u32.to_le_bytes()); // sin lista de chunks construidos
    GamePacket {
        id: ids::NETWORK_CHUNK_PUBLISHER_UPDATE,
        body,
    }
}

/// `PlayStatus` de aparición del jugador.
pub fn player_spawn() -> GamePacket {
    super::game::play_status(PLAY_STATUS_PLAYER_SPAWN)
}

/// `ChunkRadiusUpdated`.
pub fn chunk_radius_updated(radius: i32) -> GamePacket {
    let mut body = Vec::new();
    put_zigzag32(&mut body, radius);
    GamePacket {
        id: ids::CHUNK_RADIUS_UPDATED,
        body,
    }
}

fn put_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_vec2(out: &mut Vec<u8>, x: f32, y: f32) {
    put_f32(out, x);
    put_f32(out, y);
}

fn put_vec3(out: &mut Vec<u8>, x: f64, y: f64, z: f64) {
    put_f32(out, x as f32);
    put_f32(out, y as f32);
    put_f32(out, z as f32);
}

fn put_zigzag32(out: &mut Vec<u8>, value: i32) {
    put_var_i32(out, value);
}

fn put_zigzag64(out: &mut Vec<u8>, value: i64) {
    put_var_u64(out, ((value << 1) ^ (value >> 63)) as u64);
}

fn put_var_u64(out: &mut Vec<u8>, mut value: u64) {
    loop {
        if value & !0x7f == 0 {
            out.push(value as u8);
            return;
        }
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_registry_2225_empieza_con_la_entrada_vanilla_de_disc_press() {
        use crate::application::bytes::Bytes;

        let packet = item_registry();
        let mut bytes = Bytes::new(&packet.body);
        assert_eq!(packet.id, 162);
        assert_eq!(bytes.var_u32().unwrap(), 2080);
        let name_len = bytes.var_u32().unwrap() as usize;
        assert_eq!(bytes.take(name_len).unwrap(), b"minecraft:disc_press");
        assert_eq!(bytes.take(2).unwrap(), &(-1251i16).to_le_bytes());
        assert_eq!(bytes.u8().unwrap(), 0); // no está basado en componentes
        assert_eq!(bytes.var_u32().unwrap(), 4); // ItemVersion::None en ZigZag
        assert_eq!(bytes.take(3).unwrap(), &[10, 0, 0]); // compuesto de red vacío
        let shield = b"minecraft:shield";
        assert!(packet
            .body
            .windows(shield.len())
            .any(|bytes| bytes == shield));
    }

    #[test]
    fn move_player_incluye_datos_solo_en_modo_teletransporte() {
        let teleport = move_player(1, (0.0, 0.0, 0.0), (0.0, 0.0, 0.0), 2, true);
        let rotation = move_player(1, (0.0, 0.0, 0.0), (0.0, 0.0, 0.0), 3, true);
        assert_eq!(&teleport.body[28..], &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&rotation.body[28..], &[0, 0]);
    }

    #[test]
    fn level_chunk_2225_lleva_el_booleano_despues_del_payload() {
        let map = BlockMap::from_bytes(&[0; 8]).unwrap();
        let packet = level_chunk(-50, -11, &[0; 4096], 1, &map);
        assert_eq!(packet.id, 58);
        assert_eq!(
            packet.body,
            [99, 21, 0, 1, 0, 0, 0, 8, 9, 1, 0xfc, 1, 0, 1, 2, 0, 0]
        );
    }

    /// El 2225 mete `EditorLevelMigrationVersion` (int8, 0 = legado) entre
    /// «exportado del editor» y el ciclo del día. El permiso de miembro (1)
    /// queda justo antes de la distancia de visión.
    /// Cada subchunk lleva su índice Y absoluto entre el número de capas y el
    /// almacenamiento; sin él el cliente lee el almacenamiento desplazado y corta.
    #[test]
    fn cada_subchunk_lleva_su_indice_y_absoluto() {
        let map = BlockMap::shared();
        let states = vec![0i32; 2 * 4096];
        let packet = level_chunk(0, 0, &states, 1, map);
        let mut arranque = vec![9, 1, 0xFC, 0x01];
        put_zigzag32(&mut arranque, map.runtime_id(0) as i32);
        arranque.extend([9, 1, 0xFD, 0x01]);
        put_zigzag32(&mut arranque, map.runtime_id(0) as i32);
        assert!(
            packet
                .body
                .windows(arranque.len())
                .any(|ventana| ventana == arranque),
            "subchunks -4 y -3 con su índice Y"
        );
    }

    #[test]
    fn start_game_anuncia_la_version_de_migracion_del_editor() {
        let view_distance = 0x1122_3344;
        let packet = start_game(&StartInfo {
            entity_id: 1,
            game_mode: 1,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            seed: 0,
            level_name: String::new(),
            difficulty: 3,
            spawn: (7, 8, 9),
            time: 0,
            view_distance,
        });
        // Dificultad 3, spawn (7, 8, 9) y logros activados: marca única antes del editor.
        let marca = [0x06, 0x0e, 0x10, 0x12, 0x01];
        let logros = packet
            .body
            .windows(marca.len())
            .position(|ventana| ventana == marca)
            .expect("marca de spawn en LevelSettings");
        let despues = logros + marca.len();
        assert_eq!(packet.body[despues + 3], 0, "versión de migración legada");
        assert_eq!(packet.body[despues + 31], 1, "permiso de miembro");
        assert_eq!(
            &packet.body[despues + 32..despues + 36],
            &view_distance.to_le_bytes()
        );
    }
}
