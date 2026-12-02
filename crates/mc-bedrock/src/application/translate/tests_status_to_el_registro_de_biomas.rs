
    struct Enc;

    impl JsonEncoder for Enc {
        fn status(&self, _: &mc_network::domain::ServerStatus) -> String {
            String::new()
        }

        fn text_component(&self, text: &str) -> String {
            text.to_owned()
        }
    }

    fn translate_clientbound(state: &mut PlayState, packet: ClientboundPacket) -> Vec<GamePacket> {
        let payload = encode_clientbound(&packet, &Enc).unwrap();
        let (id, size) = mc_network::application::codec::varint::read(&payload)
            .unwrap()
            .unwrap();
        to_bedrock(id, &payload[size..], state).unwrap()
    }

    fn player_info(uuid: Uuid, name: &str) -> ClientboundPacket {
        ClientboundPacket::Server(ServerPacket::PlayerInfoUpdate {
            actions: info_actions::ADD_PLAYER
                | info_actions::UPDATE_GAME_MODE
                | info_actions::UPDATE_LISTED
                | info_actions::UPDATE_LATENCY,
            entries: vec![PlayerInfoUpdate {
                uuid,
                name: name.to_owned(),
                game_mode: 1,
                listed: true,
                latency: 8,
                display_name: None,
            }],
        })
    }

    fn player_entity(entity_id: i32, uuid: Uuid) -> ClientboundPacket {
        ClientboundPacket::AddPlayerEntity {
            entity_id,
            uuid,
            x: -1.25,
            y: 64.0,
            z: 2.0,
            yaw: 90.0,
            pitch: -45.0,
        }
    }

    fn send_chunk(state: &mut PlayState, x: i32, z: i32) -> Vec<GamePacket> {
        use mc_network::domain::light::ChunkLight;

        translate_clientbound(
            state,
            ClientboundPacket::LevelChunkWithLight {
                x,
                z,
                biomes: [1; 16],
                block_states: vec![0; 24 * 4096],
                light: ChunkLight {
                    sky: vec![[0; 2048]; 26],
                    block: vec![[0; 2048]; 26],
                },
            },
        )
    }

    #[test]
    fn al_entrar_bedrock_recibe_los_jugadores_existentes_despues_de_player_spawn() {
        let mut state = state();
        state.entity_id = 1;
        state.started = true;
        let uuid = Uuid::from_u128(0x01020304050607081112131415161718);
        assert!(translate_clientbound(&mut state, player_info(uuid, "Java")).is_empty());
        assert!(translate_clientbound(&mut state, player_entity(7, uuid)).is_empty());
        assert!(translate_clientbound(
            &mut state,
            ClientboundPacket::MoveEntityPos {
                entity_id: 7,
                delta: (-4096, 0, 0),
                on_ground: true,
            }
        )
        .is_empty());
        // Otro jugador entra y sale mientras el cliente todavía está cargando.
        let gone = Uuid::from_u128(8);
        translate_clientbound(&mut state, player_info(gone, "Gone"));
        translate_clientbound(&mut state, player_entity(8, gone));
        translate_clientbound(
            &mut state,
            ClientboundPacket::RemoveEntities { ids: vec![8] },
        );

        let mut out = Vec::new();
        state.remote_players.chunk_sent((-1, 0), &mut out);
        state.spawn_chunk_queued = true;
        state.announce_spawn(&mut out);
        assert_eq!(
            out.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::PLAY_STATUS]
        );
        to_java(
            &game_packet(play::ids::SET_LOCAL_PLAYER_AS_INITIALIZED, vec![1]),
            &mut state,
        )
        .unwrap();
        let out = std::mem::take(&mut state.outbound);
        assert_eq!(
            out.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::PLAYER_LIST, play::ids::ADD_PLAYER]
        );
        let wire_uuid = [8, 7, 6, 5, 4, 3, 2, 1, 24, 23, 22, 21, 20, 19, 18, 17];
        assert_eq!(&out[0].body[3..19], &wire_uuid);
        let add = &out[1].body;
        assert_eq!(&add[..16], &wire_uuid);
        assert_eq!(&add[16..23], b"\x04Java\x07\x00");
        assert_eq!(f32_le(add, 23).unwrap(), -2.25);
        assert_eq!(f32_le(add, 27).unwrap(), 64.0); // AddPlayer usa los pies
        assert_eq!(f32_le(add, 47).unwrap(), -45.0);
        assert_eq!(f32_le(add, 51).unwrap(), 90.0);
        assert_eq!(add[67], 2); // creativo en ZigZag
        assert_eq!(&add[add.len() - 4..], &(-1i32).to_le_bytes());
        assert_eq!(&out[0].body[28..32], &(-1i32).to_le_bytes());
        assert!(translate_clientbound(&mut state, player_entity(7, uuid)).is_empty());
    }

    #[test]
    fn un_java_que_entra_despues_se_mueve_y_desaparece_en_bedrock() {
        let mut state = state();
        state.entity_id = 1;
        state.started = true;
        state.spawn_chunk_queued = true;
        state.remote_players.chunk_sent((-1, 0), &mut Vec::new());
        state.announce_spawn(&mut Vec::new());
        to_java(
            &game_packet(play::ids::SET_LOCAL_PLAYER_AS_INITIALIZED, vec![1]),
            &mut state,
        )
        .unwrap();
        let uuid = Uuid::from_u128(7);
        assert!(translate_clientbound(&mut state, player_entity(7, uuid)).is_empty());
        let added = translate_clientbound(&mut state, player_info(uuid, "Java"));
        assert_eq!(
            added.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::PLAYER_LIST, play::ids::ADD_PLAYER]
        );
        let movement = translate_clientbound(
            &mut state,
            ClientboundPacket::MoveEntityPosRot {
                entity_id: 7,
                delta: (4096, 0, 0),
                yaw: -90.0,
                pitch: 0.0,
                on_ground: false,
            },
        );
        assert_eq!(movement[0].id, play::ids::MOVE_PLAYER);
        let body = &movement[0].body;
        assert_eq!(body[0], 7);
        assert_eq!(f32_le(body, 1).unwrap(), -0.25);
        assert_eq!(
            f32_le(body, 5).unwrap(),
            (64.0 + play::PLAYER_POSITION_OFFSET) as f32
        );
        assert_eq!(f32_le(body, 17).unwrap(), -90.0);
        assert_eq!(&body[25..27], &[0, 0]); // movimiento normal, en el aire

        state.remote_players.chunk_sent((-43, -10), &mut Vec::new());
        let teleport = translate_clientbound(
            &mut state,
            ClientboundPacket::SyncEntityPosition {
                entity_id: 7,
                x: -681.0,
                y: 72.0,
                z: -145.0,
                yaw: 0.0,
                pitch: 0.0,
                on_ground: true,
            },
        );
        assert_eq!(f32_le(&teleport[0].body, 1).unwrap(), -681.0);
        assert_eq!(teleport[0].body[25], 2);

        translate_clientbound(
            &mut state,
            ClientboundPacket::PlayerInfoRemove { uuids: vec![uuid] },
        );
        let removed = translate_clientbound(
            &mut state,
            ClientboundPacket::RemoveEntities { ids: vec![7, 8] },
        );
        assert_eq!(
            removed.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::REMOVE_ACTOR, play::ids::PLAYER_LIST]
        );
        assert_eq!(removed[0].body, [14]); // unique id 7 en ZigZag
        assert!(translate_clientbound(
            &mut state,
            ClientboundPacket::RemoveEntities { ids: vec![7] }
        )
        .is_empty());
    }

    #[test]
    fn solo_se_anuncia_un_jugador_cuando_bedrock_recibe_su_chunk() {
        let mut state = state();
        state.entity_id = 1;
        state.started = true;
        state.position = (28.0, 87.0, 36.0);
        let spawn = send_chunk(&mut state, 1, 2);
        assert_eq!(
            spawn.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::LEVEL_CHUNK, play::ids::PLAY_STATUS]
        );

        let uuid = Uuid::from_u128(7);
        translate_clientbound(&mut state, player_info(uuid, "Java"));
        assert!(translate_clientbound(&mut state, player_entity(7, uuid)).is_empty());
        to_java(
            &game_packet(play::ids::SET_LOCAL_PLAYER_AS_INITIALIZED, vec![1]),
            &mut state,
        )
        .unwrap();
        assert!(state.outbound.is_empty());

        let out = send_chunk(&mut state, -1, 0);
        assert_eq!(
            out.iter().map(|p| p.id).collect::<Vec<_>>(),
            [
                play::ids::LEVEL_CHUNK,
                play::ids::PLAYER_LIST,
                play::ids::ADD_PLAYER
            ]
        );
        let forgotten = translate_clientbound(
            &mut state,
            ClientboundPacket::ForgetLevelChunk { x: -1, z: 0 },
        );
        assert_eq!(
            forgotten.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::REMOVE_ACTOR, play::ids::PLAYER_LIST]
        );
        let moved = translate_clientbound(
            &mut state,
            ClientboundPacket::SyncEntityPosition {
                entity_id: 7,
                x: 28.0,
                y: 87.0,
                z: 37.0,
                yaw: 0.0,
                pitch: 0.0,
                on_ground: true,
            },
        );
        assert_eq!(
            moved.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::PLAYER_LIST, play::ids::ADD_PLAYER]
        );
    }

    #[test]
    fn el_radio_bedrock_se_recentra_cuando_cambia_el_chunk_de_java() {
        let mut state = state();
        state.started = true;
        state.position = (0.5, 83.0, 0.5);
        let out = translate_clientbound(
            &mut state,
            ClientboundPacket::SetChunkCacheCenter { x: -43, z: -10 },
        );
        assert_eq!(out[0].id, play::ids::NETWORK_CHUNK_PUBLISHER_UPDATE);
        let mut reader = Reader::new(&out[0].body);
        assert_eq!(read_zigzag(&mut reader).unwrap(), -680);
        assert_eq!(read_zigzag(&mut reader).unwrap(), 83);
        assert_eq!(read_zigzag(&mut reader).unwrap(), -152);
        assert_eq!(read_var_u64(&mut reader).unwrap(), 128);
    }

    #[test]
    fn el_chat_java_se_reenvia_a_bedrock() {
        let mut state = state();
        state.phase = Phase::Play;
        state.started = true;
        let packets = to_bedrock(
            0x7c,
            b"\x0a\x08\x00\x04text\x00\x04hola\x00\x00",
            &mut state,
        )
        .unwrap();
        assert_eq!(packets[0].id, play::ids::TEXT);
        assert_eq!(packets[0].body, b"\x00\x00\x00\x04hola\x00\x00\x00");
    }

    fn state() -> PlayState {
        let mut state = PlayState::new(PlayConfig {
            seed: 1,
            level_name: "Crate".to_owned(),
            difficulty: 1,
            view_distance: 8,
        });
        state.phase = Phase::Play;
        state
    }

    fn game_packet(id: u32, body: Vec<u8>) -> GamePacket {
        GamePacket { id, body }
    }

    fn put_var(out: &mut Vec<u8>, value: i64) {
        let mut value = value as u64;
        loop {
            if value & !0x7f == 0 {
                out.push(value as u8);
                return;
            }
            out.push((value as u8 & 0x7f) | 0x80);
            value >>= 7;
        }
    }

    fn put_zig(out: &mut Vec<u8>, value: i32) {
        put_var(out, i64::from(((value << 1) ^ (value >> 31)) as u32));
    }

    fn put_string(out: &mut Vec<u8>, value: &str) {
        put_var(out, value.len() as i64);
        out.extend_from_slice(value.as_bytes());
    }

    #[test]
    fn player_action_de_romper_es_player_action_java() {
        let mut body = Vec::new();
        put_var(&mut body, 0); // runtime id
        put_zig(&mut body, 3); // StopDestroyBlock
        put_zig(&mut body, 4);
        put_zig(&mut body, 70);
        put_zig(&mut body, -2);
        put_zig(&mut body, 0);
        put_zig(&mut body, 0);
        put_zig(&mut body, 0); // result_pos
        put_zig(&mut body, 0); // face

        let mut state = state();
        let frames = to_java(&game_packet(play::ids::PLAYER_ACTION, body), &mut state).unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        match decoded {
            Decoded::Packet(ServerboundPacket::PlayerAction {
                action, position, ..
            }) => {
                assert_eq!(action, 3);
                assert_eq!(position, BlockCoord::new(4, 70, -2));
            }
            other => panic!("se esperaba PlayerAction, llegó {other:?}"),
        }
    }

    #[test]
    fn el_registro_de_biomas_da_el_id_de_bedrock_de_cada_bioma() {
        let mut body = Vec::new();
        write_string(&mut body, BIOME_REGISTRY);
        write_varint(&mut body, 2);
        for name in ["minecraft:desert", "minecraft:plains"] {
            write_string(&mut body, name);
            body.push(0); // sin datos: los conoce el cliente
        }
        let mut state = state();
        state.phase = Phase::Configuration;
        to_bedrock(0x07, &body, &mut state).unwrap();
        assert_eq!(state.biomes.bedrock_id(0), 2);
        assert_eq!(state.biomes.bedrock_id(1), 1);
        assert!(state.biomes.unknown().is_empty());
    }
