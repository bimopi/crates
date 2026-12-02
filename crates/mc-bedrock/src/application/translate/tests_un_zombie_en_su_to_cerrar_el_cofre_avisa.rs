
    #[test]
    fn un_zombie_en_su_chunk_sale_como_actor_y_no_como_jugador() {
        let mut state = state();
        state.entity_id = 1;
        state.started = true;
        state.spawn_chunk_queued = true;
        state.remote_players.chunk_sent((0, 0), &mut Vec::new());
        state.announce_spawn(&mut Vec::new());
        to_java(
            &game_packet(play::ids::SET_LOCAL_PLAYER_AS_INITIALIZED, vec![1]),
            &mut state,
        )
        .unwrap();
        state.outbound.clear();
        let spawned = translate_clientbound(
            &mut state,
            ClientboundPacket::AddEntity {
                entity_id: 9,
                uuid: Uuid::from_u128(9),
                entity_type: 154,
                x: 1.0,
                y: 64.0,
                z: 1.0,
                data: 0,
            },
        );
        assert_eq!(spawned.len(), 1);
        assert_eq!(spawned[0].id, play::ids::ADD_ACTOR);
        assert!(spawned[0]
            .body
            .windows(b"minecraft:zombie".len())
            .any(|bytes| bytes == b"minecraft:zombie"));
        let moved = translate_clientbound(
            &mut state,
            ClientboundPacket::MoveEntityPos {
                entity_id: 9,
                delta: (4096, 0, 0),
                on_ground: true,
            },
        );
        assert_eq!(moved[0].id, play::ids::MOVE_ACTOR_ABSOLUTE);
        assert_ne!(moved[0].id, play::ids::MOVE_PLAYER);
    }

    #[test]
    fn un_golpe_sobre_un_actor_es_un_ataque_java() {
        use mc_network::application::codec::packet::{decode_serverbound, Decoded};
        use mc_network::domain::combat::packets::CombatAction;
        use mc_network::domain::{ProtocolState, ServerboundPacket};

        let mut body = Vec::new();
        put_zig(&mut body, 0); // legacy request
        body.push(0); // sin ranuras viejas
        put_var(&mut body, 3); // usar sobre un actor
        put_var(&mut body, 0); // sin acciones de inventario
        put_var(&mut body, 9); // runtime del zombie
        put_zig(&mut body, 1); // atacar
        let frames = to_java(
            &game_packet(play::ids::INVENTORY_TRANSACTION, body),
            &mut state(),
        )
        .unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        match decode_serverbound(ProtocolState::Play, &payload).unwrap() {
            Decoded::Packet(ServerboundPacket::Combat(CombatAction::Attack { entity_id: 9 })) => {}
            other => panic!("se esperaba el golpe al 9, llegó {other:?}"),
        }
    }

    #[test]
    fn elegir_la_ranura_3_cambia_la_mano_java() {
        use mc_network::application::codec::packet::{decode_serverbound, Decoded};
        use mc_network::domain::{ProtocolState, ServerboundPacket};
        use mc_registry::domain::item_registry;

        let stone = item_registry::item_id("stone").unwrap();
        let network = crate::domain::items::network_id(stone).unwrap();
        let mut body = Vec::new();
        put_var(&mut body, 1);
        body.extend_from_slice(&network.to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        body.extend_from_slice(&[0, 0, 0, 0]); // aux, sin id de red, runtime, sin datos
        body.extend_from_slice(&[3, 3, 0]); // ranura, seleccionada, ventana
        let mut state = state();
        let frames = to_java(
            &game_packet(play::ids::MOB_EQUIPMENT, body.clone()),
            &mut state,
        )
        .unwrap();
        assert_eq!(frames.len(), 1);
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        match decode_serverbound(ProtocolState::Play, &payload).unwrap() {
            Decoded::Packet(ServerboundPacket::SetCarriedItem { slot: 3 }) => {}
            other => panic!("se esperaba la ranura 3, llegó {other:?}"),
        }

        state.game_mode = 1;
        let frames = to_java(&game_packet(play::ids::MOB_EQUIPMENT, body), &mut state).unwrap();
        assert_eq!(frames.len(), 2);
        let (creative, _) = frame::decode(&frames[0]).unwrap().unwrap();
        match decode_serverbound(ProtocolState::Play, &creative).unwrap() {
            Decoded::Packet(ServerboundPacket::SetCreativeSlot { slot: 39, item }) => {
                assert_eq!(item.item_id, stone);
                assert_eq!(item.count, 1);
            }
            other => panic!("se esperaba el objeto creativo en la ranura 39, llegó {other:?}"),
        }
    }

    fn take_var(body: &mut &[u8]) -> u64 {
        let mut value = 0u64;
        for shift in 0..10 {
            let byte = body[0];
            *body = &body[1..];
            value |= u64::from(byte & 0x7f) << (shift * 7);
            if byte & 0x80 == 0 {
                return value;
            }
        }
        panic!("varint");
    }

    fn skip_descriptor(body: &mut &[u8]) {
        *body = &body[4..]; // id y cantidad
        take_var(body); // aux
        let present = body[0];
        *body = &body[1..];
        if present != 0 {
            take_var(body);
        }
        take_var(body); // runtime
        let len = take_var(body) as usize;
        *body = &body[len..];
    }

    fn java_var(out: &mut Vec<u8>, value: i32) {
        mc_network::application::codec::varint::write(out, value);
    }

    /// `OpenScreen` de cofre, su contenido y el `BlockEvent` de la tapa.
    fn abre_el_cofre(
        state: &mut PlayState,
        chest: ItemStack,
        hotbar: ItemStack,
    ) -> Vec<GamePacket> {
        use mc_network::application::codec::item;
        use mc_network::application::codec::packet::progression::translatable_nbt;
        use mc_network::application::codec::position;
        use mc_network::domain::BlockCoord;

        let mut open = Vec::new();
        java_var(&mut open, 1);
        java_var(&mut open, 2);
        open.extend(translatable_nbt("container.chest"));
        to_bedrock(0x3c, &open, state).unwrap();

        let mut slots = vec![ItemStack::empty(); 63];
        slots[0] = chest;
        slots[54] = hotbar;
        let mut content = Vec::new();
        java_var(&mut content, 1);
        java_var(&mut content, 4);
        java_var(&mut content, slots.len() as i32);
        for stack in &slots {
            item::write(&mut content, *stack);
        }
        item::write(&mut content, ItemStack::empty());
        to_bedrock(0x12, &content, state).unwrap();

        let mut event = position::pack(BlockCoord::new(4, 64, 5))
            .to_be_bytes()
            .to_vec();
        event.push(1);
        event.push(1);
        event.push(0);
        to_bedrock(0x07, &event, state).unwrap()
    }

    #[test]
    fn el_telefono_abre_el_cofre_con_la_piedra_que_ya_tiene() {
        use mc_registry::domain::item_registry;

        let stone = item_registry::item_id("stone").unwrap();
        let network = crate::domain::items::network_id(stone).unwrap();
        let mut state = state();
        state.started = true;
        let packets = abre_el_cofre(&mut state, ItemStack::one(stone), ItemStack::empty());
        let open = packets
            .iter()
            .find(|packet| packet.id == play::ids::CONTAINER_OPEN)
            .expect("abre");
        assert_eq!(open.body[0], 1);
        assert_eq!(open.body[1], 0);
        assert_eq!(*open.body.last().unwrap(), 1); // actor −1
        let content = packets
            .iter()
            .find(|packet| packet.id == play::ids::INVENTORY_CONTENT && packet.body[0] == 1)
            .expect("contenido");
        let mut body = &content.body[..];
        assert_eq!(take_var(&mut body), 1);
        assert_eq!(take_var(&mut body), 27);
        let id = i16::from_le_bytes([body[0], body[1]]);
        assert_eq!(id, network);
    }

    #[test]
    fn el_uso_del_bloque_abre_el_cofre_sin_esperar_la_tapa() {
        use mc_registry::domain::item_registry;

        let stone = item_registry::item_id("stone").unwrap();
        let mut state = state();
        state.started = true;
        state.last_block = Some((4, 64, 5));
        let mut open = Vec::new();
        java_var(&mut open, 1);
        java_var(&mut open, 2);
        open.extend(
            mc_network::application::codec::packet::progression::translatable_nbt(
                "container.chest",
            ),
        );
        to_bedrock(0x3c, &open, &mut state).unwrap();
        let mut slots = vec![ItemStack::empty(); 63];
        slots[0] = ItemStack::one(stone);
        let mut content = Vec::new();
        java_var(&mut content, 1);
        java_var(&mut content, 4);
        java_var(&mut content, slots.len() as i32);
        for stack in &slots {
            mc_network::application::codec::item::write(&mut content, *stack);
        }
        mc_network::application::codec::item::write(&mut content, ItemStack::empty());
        let packets = to_bedrock(0x12, &content, &mut state).unwrap();
        assert!(packets
            .iter()
            .any(|packet| packet.id == play::ids::CONTAINER_OPEN && packet.body[0] == 1));
    }

    #[test]
    fn una_mesa_de_trabajo_no_abre_la_ventana_del_cofre() {
        use mc_network::application::codec::packet::progression::translatable_nbt;

        let mut state = state();
        state.started = true;
        let mut open = Vec::new();
        java_var(&mut open, 1);
        java_var(&mut open, 12);
        open.extend(translatable_nbt("container.crafting"));
        let packets = to_bedrock(0x3c, &open, &mut state).unwrap();
        assert!(packets
            .iter()
            .all(|packet| packet.id != play::ids::CONTAINER_OPEN));
    }

    #[test]
    fn mover_la_barra_al_cofre_es_un_clic_java_y_el_telefono_recibe_la_pila() {
        use mc_network::application::codec::frame;
        use mc_network::application::codec::packet::{decode_serverbound, Decoded};
        use mc_network::domain::{ProtocolState, ServerboundPacket};
        use mc_registry::domain::item_registry;

        let stone = item_registry::item_id("stone").unwrap();
        let mut state = state();
        state.started = true;
        abre_el_cofre(&mut state, ItemStack::empty(), ItemStack::new(stone, 2));

        let mut body = Vec::new();
        put_var(&mut body, 1);
        put_zig(&mut body, -5);
        put_var(&mut body, 1);
        put_var(&mut body, 0); // tomar
        body.push(0); // tipo interno
        body.push(1); // una unidad
        body.extend_from_slice(&[28, 0, 0, 0, 0, 0, 0]); // barra, ranura 0, id de red 0
        body.extend_from_slice(&[7, 0, 3, 0, 0, 0, 0]); // cofre, ranura 3
        put_var(&mut body, 0);
        put_zig(&mut body, 0);
        let frames = to_java(
            &game_packet(play::ids::ITEM_STACK_REQUEST, body),
            &mut state,
        )
        .unwrap();
        assert_eq!(frames.len(), 3);
        let slots: Vec<i16> = frames
            .iter()
            .map(|frame| {
                let (payload, _) = frame::decode(frame).unwrap().unwrap();
                match decode_serverbound(ProtocolState::Play, &payload).unwrap() {
                    Decoded::Packet(ServerboundPacket::ContainerClick {
                        container_id: 1,
                        state_id: 4,
                        slot,
                        button,
                        click_type: 0,
                    }) => {
                        let _ = button;
                        slot
                    }
                    other => panic!("se esperaba un clic del cofre, llegó {other:?}"),
                }
            })
            .collect();
        assert_eq!(slots, vec![54, 3, 54]);
        let response = state
            .outbound
            .iter()
            .find(|packet| packet.id == play::ids::ITEM_STACK_RESPONSE)
            .expect("respuesta");
        assert_eq!(response.body[1], 0);
        assert!(
            response.body.windows(2).any(|pair| pair == [3, 1]),
            "la ranura 3 queda con una unidad"
        );
        assert_eq!(state.menu[36].count, 1);
        assert_eq!(state.open_chest.as_ref().unwrap().slots[3].item_id, stone);
        assert_eq!(state.open_chest.as_ref().unwrap().slots[3].count, 1);
    }

    #[test]
    fn cerrar_el_cofre_avisa_a_java_y_contesta_con_tipo_menos_nueve() {
        use mc_network::application::codec::frame;
        use mc_network::application::codec::packet::{decode_serverbound, Decoded};
        use mc_network::domain::{ProtocolState, ServerboundPacket};

        let mut state = state();
        state.started = true;
        abre_el_cofre(&mut state, ItemStack::empty(), ItemStack::empty());
        let frames = to_java(
            &game_packet(play::ids::CONTAINER_CLOSE, vec![1, 0, 0]),
            &mut state,
        )
        .unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        match decode_serverbound(ProtocolState::Play, &payload).unwrap() {
            Decoded::Packet(ServerboundPacket::ContainerClose { container_id: 1 }) => {}
            other => panic!("se esperaba cerrar el cofre 1, llegó {other:?}"),
        }
        let close = state.outbound.last().expect("respuesta");
        assert_eq!(close.id, play::ids::CONTAINER_CLOSE);
        assert_eq!(close.body, vec![1, 247, 0]);
        assert!(state.open_chest.is_none());
    }
