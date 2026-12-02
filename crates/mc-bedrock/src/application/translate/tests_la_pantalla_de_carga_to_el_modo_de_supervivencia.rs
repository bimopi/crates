
    #[test]
    fn la_pantalla_de_carga_del_cliente_no_se_cuenta_como_ignorada() {
        let mut state = state();
        let frames = to_java(
            &game_packet(play::ids::LOADING_SCREEN, vec![0, 0]),
            &mut state,
        );
        assert_eq!(frames, Ok(Vec::new()));
    }

    #[test]
    fn text_de_chat_es_chat_java() {
        let mut body = Vec::new();
        body.push(0); // localize
        put_var(&mut body, 0); // TextData::MessageOnly
        body.push(1); // TextPacketType::Chat
        put_string(&mut body, "hola");

        let mut state = state();
        let frames = to_java(&game_packet(play::ids::TEXT, body), &mut state).unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        match decoded {
            Decoded::Packet(ServerboundPacket::Chat { message }) => assert_eq!(message, "hola"),
            other => panic!("se esperaba Chat, llegó {other:?}"),
        }
    }

    #[test]
    fn player_auth_input_convierte_la_altura_a_los_pies() {
        let mut body = Vec::new();
        body.extend_from_slice(&(-12.0f32).to_le_bytes()); // pitch (Vec2.x)
        body.extend_from_slice(&90.0f32.to_le_bytes()); // yaw (Vec2.y)
        body.extend_from_slice(&1.5f32.to_le_bytes());
        body.extend_from_slice(&((64.0 + play::PLAYER_POSITION_OFFSET) as f32).to_le_bytes());
        body.extend_from_slice(&(-3.25f32).to_le_bytes());
        body.resize(64, 0); // el resto del paquete no hace falta para el movimiento
        let mut state = state();
        let frames = to_java(&game_packet(play::ids::PLAYER_AUTH_INPUT, body), &mut state).unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        match decoded {
            Decoded::Packet(ServerboundPacket::MovePlayer {
                position: Some((x, y, z)),
                rotation: Some((yaw, pitch)),
                ..
            }) => {
                assert_eq!((x, z), (1.5, -3.25));
                assert!((y - 64.0).abs() < 1e-5);
                assert_eq!((yaw, pitch), (90.0, -12.0));
            }
            other => panic!("se esperaba MovePlayer, llegó {other:?}"),
        }
    }

    #[test]
    fn inventory_transaction_de_colocar_es_use_item_on() {
        fn var(out: &mut Vec<u8>, value: i64) {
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
        fn zig(out: &mut Vec<u8>, value: i32) {
            var(out, i64::from(((value << 1) ^ (value >> 31)) as u32));
        }
        fn f32le(out: &mut Vec<u8>, value: f32) {
            out.extend_from_slice(&value.to_le_bytes());
        }

        let mut body = Vec::new();
        zig(&mut body, 0); // legacy_request_id
        body.push(0); // sin legacy set item slots
        var(&mut body, 2); // ItemUseInventoryTransaction
        var(&mut body, 0); // sin acciones
        var(&mut body, 0); // action_type: clic sobre bloque
        var(&mut body, 0); // trigger_type
        zig(&mut body, 4);
        zig(&mut body, 70);
        zig(&mut body, -2);
        body.push(1); // cara: arriba
        zig(&mut body, 0); // ranura
        var(&mut body, 0); // mano principal
        body.extend_from_slice(&[0, 0, 0, 0]); // id i16 + pila u16
        var(&mut body, 0); // aux
        body.push(0); // sin net id
        var(&mut body, 0); // block runtime id
        var(&mut body, 0); // sin datos de objeto
        for _ in 0..3 {
            f32le(&mut body, 0.0); // from_position
        }
        f32le(&mut body, 4.5);
        f32le(&mut body, 70.9);
        f32le(&mut body, -1.5); // click_position
        var(&mut body, 0); // bloque destino
        var(&mut body, 0); // predicción
        var(&mut body, 0); // enfriamiento

        let mut state = state();
        let frames = to_java(
            &game_packet(play::ids::INVENTORY_TRANSACTION, body),
            &mut state,
        )
        .unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        match decoded {
            Decoded::Packet(ServerboundPacket::UseItemOn {
                position,
                direction,
                hit_y,
                ..
            }) => {
                assert_eq!(position, BlockCoord::new(4, 70, -2));
                assert_eq!(direction, 1);
                assert!((hit_y - 0.9).abs() < 1e-3, "hit_y = {hit_y}");
            }
            other => panic!("se esperaba UseItemOn, llegó {other:?}"),
        }
    }

    #[test]
    fn bloquear_una_piedra_usa_el_runtime_id_de_la_tabla() {
        use mc_network::application::codec::packet::encode_clientbound;
        struct Enc;
        impl mc_network::ports::JsonEncoder for Enc {
            fn status(&self, _: &mc_network::domain::ServerStatus) -> String {
                String::new()
            }
            fn text_component(&self, text: &str) -> String {
                text.to_owned()
            }
        }
        let stone = BlockMap::shared().stone_java();
        let packet = ClientboundPacket::BlockUpdate {
            position: BlockCoord::new(4, 70, -2),
            state: stone,
        };
        let payload = encode_clientbound(&packet, &Enc).unwrap();
        let id = payload[0] as i32;
        let mut state = state();
        let packets = to_bedrock(id, &payload[1..], &mut state).unwrap();
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].id, play::ids::UPDATE_BLOCK);
        let expected = BlockMap::shared().runtime_id(stone);
        let mut body = &packets[0].body[..];
        // posición: 3 varints con signo, y luego el runtime id.
        for _ in 0..3 {
            let (_, used) = mc_network::application::codec::varint::read(body)
                .unwrap()
                .unwrap();
            body = &body[used..];
        }
        let (runtime, _) = mc_network::application::codec::varint::read(body)
            .unwrap()
            .unwrap();
        assert_eq!(runtime as u32, expected);
    }

    #[test]
    fn la_oferta_de_packs_anuncia_la_version_0_0_0() {
        let info = play::resource_packs_info();
        // 4 banderas, 16 bytes de uuid, luego la cadena.
        assert_eq!(&info.body[20..26], &[5, b'0', b'.', b'0', b'.', b'0']);
    }

    #[test]
    fn start_game_espera_la_confirmacion_de_la_pila() {
        use mc_network::application::codec::packet::encode_clientbound;
        struct Enc;
        impl mc_network::ports::JsonEncoder for Enc {
            fn status(&self, _: &mc_network::domain::ServerStatus) -> String {
                String::new()
            }
            fn text_component(&self, text: &str) -> String {
                text.to_owned()
            }
        }

        let mut state = PlayState::new(PlayConfig {
            seed: 1,
            level_name: "Crate".to_owned(),
            difficulty: 1,
            view_distance: 8,
        });
        state.phase = Phase::Configuration;
        let offer = to_bedrock(0x03, &[], &mut state).unwrap();
        assert_eq!(offer.len(), 1);
        assert_eq!(offer[0].id, play::ids::RESOURCE_PACKS_INFO);

        let position = ClientboundPacket::PlayerPosition {
            teleport_id: 1,
            x: 1.0,
            y: 64.0,
            z: 2.0,
            yaw: 0.0,
            pitch: 0.0,
        };
        let payload = encode_clientbound(&position, &Enc).unwrap();
        let id = payload[0] as i32;
        let early = to_bedrock(id, &payload[1..], &mut state).unwrap();
        assert!(early.is_empty(), "StartGame no sale antes de la pila");
        assert!(!state.started);

        let mut finished = Vec::new();
        put_var(&mut finished, 2);
        put_string(&mut finished, "");
        to_java(
            &game_packet(play::ids::RESOURCE_PACK_CLIENT_RESPONSE, finished),
            &mut state,
        )
        .unwrap();
        assert_eq!(state.outbound.len(), 1);
        assert_eq!(state.outbound[0].id, play::ids::RESOURCE_PACK_STACK);
        state.outbound.clear();

        let mut stack_done = Vec::new();
        put_var(&mut stack_done, 3);
        put_string(&mut stack_done, "");
        to_java(
            &game_packet(play::ids::RESOURCE_PACK_CLIENT_RESPONSE, stack_done),
            &mut state,
        )
        .unwrap();
        let ids: Vec<u32> = state.outbound.iter().map(|packet| packet.id).collect();
        let jigsaw = ids
            .iter()
            .position(|id| *id == play::ids::JIGSAW_STRUCTURE_DATA)
            .expect("jigsaw");
        let start = ids
            .iter()
            .position(|id| *id == play::ids::START_GAME)
            .expect("start game");
        assert!(jigsaw < start);
        assert_eq!(ids[start + 1], play::ids::ITEM_REGISTRY);
        assert_eq!(*ids.last().unwrap(), play::ids::CHUNK_RADIUS_UPDATED);
        assert!(!state.spawn_announced);
        assert!(state.started);
    }

    #[test]
    fn el_aviso_de_violacion_nombra_el_paquete_y_no_se_cuenta_como_ignorado() {
        let mut body = Vec::new();
        put_zig(&mut body, 0);
        put_zig(&mut body, 2);
        put_zig(&mut body, 11);
        put_string(&mut body, "StartGame");
        let mut state = state();
        let frames = to_java(
            &game_packet(play::ids::PACKET_VIOLATION_WARNING, body),
            &mut state,
        )
        .unwrap();
        assert!(frames.is_empty());
        assert!(state.ignored.is_empty());
        assert!(state.notes[0].contains("paquete 11"));
        assert!(state.notes[0].contains("StartGame"));
    }

    #[test]
    fn la_piedra_de_la_barra_java_llega_con_el_id_de_bedrock() {
        use mc_registry::domain::item_registry;

        let stone = item_registry::item_id("stone").unwrap();
        let pick = item_registry::item_id("wooden_pickaxe").unwrap();
        let network = crate::domain::items::network_id(stone).unwrap();
        let pick_network = crate::domain::items::network_id(pick).unwrap();
        let mut slots = vec![ItemStack::empty(); 46];
        slots[36] = ItemStack::one(stone);
        slots[37] = ItemStack::one(pick);
        let mut state = state();
        state.started = true;
        let packets = translate_clientbound(
            &mut state,
            ClientboundPacket::SetContainerContent { state_id: 1, slots },
        );
        let inventory = packets
            .iter()
            .find(|packet| packet.id == play::ids::INVENTORY_CONTENT && packet.body[0] == 0)
            .expect("ventana 0");
        assert_eq!(
            packets
                .iter()
                .filter(|packet| packet.id == play::ids::PLAYER_HOTBAR)
                .count(),
            1
        );
        assert_eq!(
            packets
                .iter()
                .filter(|packet| packet.id == play::ids::MOB_EQUIPMENT)
                .count(),
            1
        );
        let mut body = &inventory.body[..];
        assert_eq!(take_var(&mut body), 0);
        assert_eq!(take_var(&mut body), 36);
        let id = i16::from_le_bytes([body[0], body[1]]);
        assert_eq!(id, network);
        skip_descriptor(&mut body);
        let pick_id = i16::from_le_bytes([body[0], body[1]]);
        assert_eq!(pick_id, pick_network);
        assert_ne!(i32::from(pick_id), pick);
        // La piedra ya se saltó. Quedan el pico y 34 casillas vacías, y luego el nombre.
        for _ in 0..35 {
            skip_descriptor(&mut body);
        }
        assert_eq!(&body[..2], &[0, 0]);
    }

    #[test]
    fn la_vida_java_sale_como_zigzag() {
        let mut state = state();
        state.started = true;
        let packets = translate_clientbound(
            &mut state,
            ClientboundPacket::SetHealth {
                health: 20.0,
                food: 20,
                saturation: 5.0,
            },
        );
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].id, play::ids::SET_HEALTH);
        assert_eq!(packets[0].body, [40]); // zigzag de 20
    }

    #[test]
    fn el_modo_de_supervivencia_entra_en_start_game() {
        let mut state = PlayState::new(PlayConfig {
            seed: 1,
            level_name: "Crate".to_owned(),
            difficulty: 1,
            view_distance: 8,
        });
        state.phase = Phase::Configuration;
        to_bedrock(0x03, &[], &mut state).unwrap();
        let mode = translate_clientbound(
            &mut state,
            ClientboundPacket::GameEvent {
                event: 3,
                param: 0.0,
            },
        );
        assert!(mode.is_empty());
        let position = ClientboundPacket::PlayerPosition {
            teleport_id: 1,
            x: 1.0,
            y: 64.0,
            z: 2.0,
            yaw: 0.0,
            pitch: 0.0,
        };
        assert!(translate_clientbound(&mut state, position).is_empty());
        let mut finished = Vec::new();
        put_var(&mut finished, 2);
        put_string(&mut finished, "");
        to_java(
            &game_packet(play::ids::RESOURCE_PACK_CLIENT_RESPONSE, finished),
            &mut state,
        )
        .unwrap();
        state.outbound.clear();
        let mut stack_done = Vec::new();
        put_var(&mut stack_done, 3);
        put_string(&mut stack_done, "");
        to_java(
            &game_packet(play::ids::RESOURCE_PACK_CLIENT_RESPONSE, stack_done),
            &mut state,
        )
        .unwrap();
        let start = state
            .outbound
            .iter()
            .find(|packet| packet.id == play::ids::START_GAME)
            .expect("start game");
        // unique id 0, runtime 0, modo supervivencia (zigzag 0). Creativo sería 2.
        assert_eq!(&start.body[..3], &[0, 0, 0]);
    }
