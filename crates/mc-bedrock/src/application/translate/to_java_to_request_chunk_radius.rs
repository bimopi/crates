
/// Un paquete Bedrock (id de 10 bits + cuerpo) hacia uno o varios marcos Java sin comprimir.
pub fn to_java(packet: &GamePacket, state: &mut PlayState) -> Result<Vec<Vec<u8>>, TranslateError> {
    let payload = match packet.id {
        play::ids::PLAYER_AUTH_INPUT => player_auth_input(&packet.body, state),
        play::ids::PLAYER_ACTION => player_action(&packet.body, state),
        play::ids::INVENTORY_TRANSACTION => inventory_transaction(&packet.body, state),
        play::ids::MOB_EQUIPMENT => mob_equipment(&packet.body, state),
        play::ids::ITEM_STACK_REQUEST => chests::item_stack_request(&packet.body, state),
        play::ids::CONTAINER_CLOSE => chests::container_close(&packet.body, state),
        play::ids::TEXT => text(&packet.body),
        play::ids::COMMAND_REQUEST => command_request(&packet.body),
        play::ids::REQUEST_CHUNK_RADIUS => request_chunk_radius(&packet.body, state),
        play::ids::RESOURCE_PACK_CLIENT_RESPONSE => {
            resource_pack_response(&packet.body, state)?;
            Ok(Vec::new())
        }
        play::ids::CLIENT_CACHE_STATUS | play::ids::LOADING_SCREEN => Ok(Vec::new()),
        // InteractUpdate solo informa qué actor está mirando el cliente; no es un clic.
        play::ids::INTERACT if packet.body.first() == Some(&4) => Ok(Vec::new()),
        play::ids::SET_LOCAL_PLAYER_AS_INITIALIZED => {
            let id = read_var_u64(&mut Reader::new(&packet.body))?;
            if state.started && id == state.entity_id as u64 && !state.local_initialized {
                state.local_initialized = true;
                state
                    .notes
                    .push("Bedrock: el cliente confirmó la inicialización local".to_owned());
                if state.spawn_announced {
                    state.remote_players.start(&mut state.outbound);
                }
            }
            Ok(Vec::new())
        }
        play::ids::PACKET_VIOLATION_WARNING => {
            state.notes.push(packet_violation(&packet.body));
            Ok(Vec::new())
        }
        _ => return Err(TranslateError::Unsupported { id: packet.id }),
    }?;
    Ok(payload
        .into_iter()
        .map(|payload| frame::encode(&payload))
        .collect())
}

/// `PlayerAuthInput` -> `MovePlayer` con posición, rotación y `on_ground`.
fn player_auth_input(body: &[u8], state: &mut PlayState) -> Result<Vec<Vec<u8>>, TranslateError> {
    if body.len() < 20 {
        return Err(TranslateError::Malformed);
    }
    // En Bedrock la rotación es `Vec2 { x: pitch, y: yaw }`.
    let pitch = f32_le(body, 0)?;
    let yaw = f32_le(body, 4)?;
    let x = f64::from(f32_le(body, 8)?);
    let y = f64::from(f32_le(body, 12)?) - play::PLAYER_POSITION_OFFSET;
    let z = f64::from(f32_le(body, 16)?);
    if !(x.is_finite() && y.is_finite() && z.is_finite() && yaw.is_finite() && pitch.is_finite()) {
        return Err(TranslateError::Malformed);
    }
    if state.spawn_announced {
        state.position = (x, y, z);
        state.rotation = (yaw, pitch);
    }
    Ok(vec![move_player_frame(x, y, z, yaw, pitch, true)])
}

/// `PlayerAction` -> `PlayerAction`: romper empieza, cancela o para.
fn player_action(body: &[u8], state: &mut PlayState) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let _runtime = read_var_u64(&mut reader)?;
    let action = read_zigzag(&mut reader)?;
    let x = read_zigzag(&mut reader)?;
    let y = read_zigzag(&mut reader)?;
    let z = read_zigzag(&mut reader)?;
    let _result = (
        read_zigzag(&mut reader)?,
        read_zigzag(&mut reader)?,
        read_zigzag(&mut reader)?,
    );
    let _face = read_zigzag(&mut reader)?;
    // Bedrock `PlayerActionType` (con signo): 1 empezar, 2 cancelar, 3 parar, 14 romper en
    // creativo. Java 26.3: 0 empezar, 2 cancelar, 3 parar. Los de progreso (19, 27, 28) no
    // hacen falta: la sesión mide el tiempo desde el 0 y rompe al parar.
    let java_action = match action {
        1 | 14 => 0,
        2 => 2,
        3 => 3,
        19 | 27 | 28 => return Ok(Vec::new()),
        _ => {
            return Err(TranslateError::Unsupported {
                id: play::ids::PLAYER_ACTION,
            })
        }
    };
    state.sequence = state.sequence.wrapping_add(1);
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x29); // ServerboundPlayerActionPacket
    put_var_u32(&mut payload, java_action);
    payload.extend_from_slice(&position::pack(BlockCoord::new(x, y, z)).to_be_bytes());
    payload.push(0); // dirección abajo
    put_var_u32(&mut payload, state.sequence as u32);
    Ok(vec![payload])
}

/// `InventoryTransaction` de colocar un bloque -> `UseItemOn` con posición, cara y `hit_y`.
///
/// El orden de campos sale del esquema público (valentine_gen de `work/axolotl-upstream`,
/// protocolo 1.26.51, misma tanda de paquetes): `legacy_request_id`, la lista opcional de
/// slots, el discriminante y, para `ItemUseInventoryTransaction`, las acciones, el tipo de
/// acción, la posición de bloque, la cara, la ranura, la mano, el objeto, las posiciones y
/// el bloque destino. Solo se traduce el clic sobre bloque (`action_type` 0): el resto
/// (soltar, usar sobre entidad) se cuenta como no soportado.
fn inventory_transaction(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Vec<Vec<u8>>, TranslateError> {
    let unsupported = || TranslateError::Unsupported {
        id: play::ids::INVENTORY_TRANSACTION,
    };
    let mut reader = Reader::new(body);
    let _legacy_request_id = read_zigzag(&mut reader)?;
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        let count = read_var_u64(&mut reader)? as usize;
        for _ in 0..count {
            skip_legacy_set_slot(&mut reader)?;
        }
    }
    // 2 = usar sobre un bloque. 3 = usar sobre un actor (el golpe).
    match read_var_u64(&mut reader)? {
        2 => {}
        3 => return use_on_actor(&mut reader),
        _ => return Err(unsupported()),
    }
    let actions = read_var_u64(&mut reader)? as usize;
    for _ in 0..actions {
        skip_inventory_action(&mut reader)?;
    }
    let action_type = read_var_u64(&mut reader)?;
    let _trigger_type = read_var_u64(&mut reader)?;
    let x = read_zigzag(&mut reader)?;
    let y = read_zigzag(&mut reader)?;
    let z = read_zigzag(&mut reader)?;
    let face = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let _slot = read_zigzag(&mut reader)?;
    let _hand = read_var_u64(&mut reader)?;
    skip_item(&mut reader)?;
    let _from_position = read_vec3(&mut reader)?;
    let click_position = read_vec3(&mut reader)?;
    if action_type != 0 || face > 5 {
        return Err(unsupported());
    }
    state.last_block = Some((x, y, z));
    // `hit_y` de Java es la altura del clic dentro del bloque clicado (0..1).
    let hit_y = (click_position.1 - y as f32).clamp(0.0, 1.0);
    state.sequence = state.sequence.wrapping_add(1);
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x42); // ServerboundUseItemOnPacket
    put_var_u32(&mut payload, 0); // mano principal
    payload.extend_from_slice(&position::pack(BlockCoord::new(x, y, z)).to_be_bytes());
    put_var_u32(&mut payload, u32::from(face));
    payload.extend_from_slice(&0.5f32.to_be_bytes()); // click_x
    payload.extend_from_slice(&hit_y.to_be_bytes());
    payload.extend_from_slice(&0.5f32.to_be_bytes()); // click_z
    payload.push(1); // dentro del bloque
    payload.push(0); // sin borde del mundo
    put_var_u32(&mut payload, state.sequence as u32);
    Ok(vec![payload])
}

/// `ItemUseOnActor` con acción Attack (1) -> `ServerboundAttackPacket`.
/// El runtime id es el mismo id de entidad que anunció `AddActor`.
fn use_on_actor(reader: &mut Reader<'_>) -> Result<Vec<Vec<u8>>, TranslateError> {
    let actions = read_var_u64(reader)? as usize;
    for _ in 0..actions {
        skip_inventory_action(reader)?;
    }
    let runtime = read_var_u64(reader)?;
    let action = read_zigzag(reader)?;
    if action != 1 {
        return Err(TranslateError::Unsupported {
            id: play::ids::INVENTORY_TRANSACTION,
        });
    }
    let entity_id = i32::try_from(runtime).map_err(|_| TranslateError::Malformed)?;
    let mut payload = Vec::new();
    mc_network::application::codec::varint::write(&mut payload, 0x01);
    mc_network::application::codec::varint::write(&mut payload, entity_id);
    Ok(vec![payload])
}

/// `InventorySource` (tipo, contenedor y banderas opcionales) + ranura + dos objetos.
fn skip_inventory_action(reader: &mut Reader<'_>) -> Result<(), TranslateError> {
    let _source_type = read_var_u64(reader)?;
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        reader.skip(1).map_err(|_| TranslateError::Malformed)?; // container id (i8)
    }
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        read_var_u64(reader)?; // bit flags (enum)
    }
    let _slot = read_var_u64(reader)?;
    skip_item(reader)?;
    skip_item(reader)?;
    Ok(())
}

/// `MobEquipment` de la ventana 0 elige la ranura de la barra. En creativo, además,
/// deja ese objeto en la mano Java: sin pila, colocar no hace nada.
fn mob_equipment(body: &[u8], state: &mut PlayState) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let _runtime = read_var_u64(&mut reader)?;
    let (network_id, count) = read_item_id(&mut reader)?;
    let slot = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let selected = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let container = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    if container != 0 {
        return Err(TranslateError::Unsupported {
            id: play::ids::MOB_EQUIPMENT,
        });
    }
    let selected = i16::from(selected.min(8));
    let mut frames = Vec::new();
    if state.game_mode == 1 && count > 0 {
        if let Some(java_id) = crate::domain::items::java_id(network_id) {
            let stack = ItemStack::new(java_id, i32::from(count));
            let mut creative = Vec::new();
            put_var_u32(&mut creative, 0x39);
            creative.extend_from_slice(&(HOTBAR_MENU_START as i16 + selected).to_be_bytes());
            mc_network::application::codec::item::write(&mut creative, stack);
            frames.push(creative);
        }
    }
    let mut carried = Vec::new();
    put_var_u32(&mut carried, 0x36);
    carried.extend_from_slice(&selected.to_be_bytes());
    frames.push(carried);
    let _slot = slot;
    Ok(frames)
}

/// Id y cantidad de un descriptor de objeto; el resto se salta igual que `skip_item`.
fn read_item_id(reader: &mut Reader<'_>) -> Result<(i16, u16), TranslateError> {
    let id_bytes = reader
        .read_bytes(2)
        .map_err(|_| TranslateError::Malformed)?;
    let count_bytes = reader
        .read_bytes(2)
        .map_err(|_| TranslateError::Malformed)?;
    let id = i16::from_le_bytes([id_bytes[0], id_bytes[1]]);
    let count = u16::from_le_bytes([count_bytes[0], count_bytes[1]]);
    read_var_u64(reader)?;
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        read_var_u64(reader)?;
    }
    read_var_u64(reader)?;
    let length = read_var_u64(reader)? as usize;
    reader.skip(length).map_err(|_| TranslateError::Malformed)?;
    Ok((id, count))
}

/// `NetworkItemStackDescriptorSerializedData`: id, pila, daño, id de red opcional,
/// bloque y los datos serializados (longitud VarInt y bytes).
fn skip_item(reader: &mut Reader<'_>) -> Result<(), TranslateError> {
    reader.skip(4).map_err(|_| TranslateError::Malformed)?; // id i16 + pila u16
    read_var_u64(reader)?; // aux_value
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        read_var_u64(reader)?; // net_id (ZigZag32)
    }
    read_var_u64(reader)?; // block_runtime_id
    let length = read_var_u64(reader)? as usize;
    reader.skip(length).map_err(|_| TranslateError::Malformed)?;
    Ok(())
}

/// `LegacySetSlot`: contenedor y la lista de ranuras como bloque de bytes con longitud.
fn skip_legacy_set_slot(reader: &mut Reader<'_>) -> Result<(), TranslateError> {
    let _container = read_var_u64(reader)?;
    let length = read_var_u64(reader)? as usize;
    reader.skip(length).map_err(|_| TranslateError::Malformed)?;
    Ok(())
}

fn read_vec3(reader: &mut Reader<'_>) -> Result<(f32, f32, f32), TranslateError> {
    Ok((
        read_f32_le(reader)?,
        read_f32_le(reader)?,
        read_f32_le(reader)?,
    ))
}

/// Un `f32` de Bedrock (little-endian); el `Reader` de Java es big-endian.
fn read_f32_le(reader: &mut Reader<'_>) -> Result<f32, TranslateError> {
    let bytes = reader
        .read_bytes(4)
        .map_err(|_| TranslateError::Malformed)?;
    Ok(f32::from_le_bytes(bytes.try_into().unwrap()))
}

/// `Text` de chat -> `Chat`.
fn text(body: &[u8]) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let _localize = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    // `TextData` es una unión: 0 solo mensaje, 1 autor y mensaje, 2 mensaje y parámetros.
    let variant = read_var_u64(&mut reader)?;
    let _message_type = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let message = match variant {
        0 => reader
            .read_string(65_536)
            .map_err(|_| TranslateError::Malformed)?,
        1 => {
            reader
                .read_string(256)
                .map_err(|_| TranslateError::Malformed)?;
            reader
                .read_string(65_536)
                .map_err(|_| TranslateError::Malformed)?
        }
        2 => reader
            .read_string(65_536)
            .map_err(|_| TranslateError::Malformed)?,
        _ => {
            return Err(TranslateError::Unsupported {
                id: play::ids::TEXT,
            })
        }
    };
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x09); // ServerboundChatPacket
    put_string(&mut payload, &message);
    Ok(vec![payload])
}

/// `CommandRequest` -> `ChatCommand` sin la barra.
fn command_request(body: &[u8]) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let command = reader
        .read_string(1000)
        .map_err(|_| TranslateError::Malformed)?;
    let command = command.strip_prefix('/').unwrap_or(&command).to_owned();
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x07); // ServerboundChatCommandPacket
    put_string(&mut payload, &command);
    Ok(vec![payload])
}

/// `ResourcePackClientResponse`: 2 (o cancelar, no hay packs) manda la pila;
/// 3, con la pila ya mandada, suelta `StartGame` si la posición ya llegó.
fn resource_pack_response(body: &[u8], state: &mut PlayState) -> Result<(), TranslateError> {
    let mut reader = Reader::new(body);
    let status = read_var_u64(&mut reader)?;
    match (state.pack_stage, status) {
        (PackStage::AwaitingDownload, 0 | 2) => {
            state.pack_stage = PackStage::AwaitingStack;
            state.outbound.push(play::resource_pack_stack());
        }
        (PackStage::AwaitingStack, 3) => {
            state.pack_stage = PackStage::Ready;
            let spawn = state.release_spawn();
            state.outbound.extend(spawn);
        }
        _ => {}
    }
    Ok(())
}

/// `RegistryData` de la configuración: solo el registro de biomas. Guarda su orden, que es
/// el que usan los ids de bioma de los chunks.
fn biome_registry(body: &[u8], state: &mut PlayState) -> Result<(), TranslateError> {
    let mut reader = JavaReader::new(body);
    let registry = reader.string().map_err(|_| TranslateError::Malformed)?;
    if registry != BIOME_REGISTRY {
        return Ok(());
    }
    let count = reader.length().map_err(|_| TranslateError::Malformed)?;
    let mut names = Vec::with_capacity(count);
    for _ in 0..count {
        names.push(reader.string().map_err(|_| TranslateError::Malformed)?);
        if reader.bool().map_err(|_| TranslateError::Malformed)? {
            skip_network_nbt(&mut reader).map_err(|_| TranslateError::Malformed)?;
        }
    }
    state.biomes = BiomeMap::from_registry(&names);
    for name in state.biomes.unknown() {
        state
            .notes
            .push(format!("traducción: bioma sin id de Bedrock: {name}"));
    }
    Ok(())
}

/// `PacketViolationWarning`: tipo, gravedad, id del paquete y el texto.
fn packet_violation(body: &[u8]) -> String {
    let mut reader = Reader::new(body);
    let kind = read_zigzag(&mut reader).unwrap_or(-1);
    let severity = read_zigzag(&mut reader).unwrap_or(-1);
    let packet_id = read_zigzag(&mut reader).unwrap_or(-1);
    let context = reader
        .read_string(4096)
        .unwrap_or_else(|_| "(sin texto)".to_owned());
    format!(
        "traducción: el cliente rechazó el paquete {packet_id} (tipo {kind}, gravedad {severity}): {context}"
    )
}

/// `RequestChunkRadius` -> `ClientInformation` una sola vez, y el radio que el cliente pidió.
fn request_chunk_radius(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let radius = read_zigzag(&mut reader)?;
    let radius = radius.clamp(2, state.config.view_distance.clamp(2, 32));
    state.outbound.push(play::chunk_radius_updated(radius));
    if state.client_info_sent {
        return Ok(Vec::new());
    }
    state.client_info_sent = true;
    let distance = radius as u8;
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x0e); // ServerboundClientInformationPacket (Play)
    put_string(&mut payload, "en_us");
    payload.push(distance);
    Ok(vec![payload])
}
