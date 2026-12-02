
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
