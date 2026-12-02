//! Traducción de los bytes reales que escribe el códec del servidor (`mc-network`).
//!
//! Cada prueba codifica un paquete de 26.3 con `encode_clientbound`, lo pasa por el
//! traductor y comprueba campo a campo el formato de 26.2 / 26.1 descrito en
//! ViaVersion (`Protocol26_2To26_3`, `EntityPacketRewriter26_3`, `Protocol26_1To26_2`).

use mc_commands::application::{argument, literal, CommandContext, CommandDispatcher};
use mc_commands::domain::arguments::ArgumentType;
use mc_commands::domain::error::CommandResult;
use mc_commands::domain::text::Text;
use mc_commands::ports::CommandSource;
use mc_network::application::codec::packet::encode_clientbound;
use mc_network::domain::flat_world::SECTION_COUNT;
use mc_network::domain::light::{ChunkLight, LIGHT_SECTIONS};
use mc_network::domain::server_packets::ServerPacket;
use mc_network::domain::{BlockCoord, ClientboundPacket, ItemStack, ServerStatus, Uuid};
use mc_network::ports::JsonEncoder;
use mc_protocol_java::application::chunk::{read_container, ContainerFormat};
use mc_protocol_java::application::wire::{skip_network_nbt, write_string, write_varint, Reader};
use mc_protocol_java::application::{Phase, Translator};
use mc_protocol_java::domain::packet_names::{
    id_of, CONFIGURATION_CLIENTBOUND_26_3, PLAY_CLIENTBOUND_26_1,
};
use mc_protocol_java::domain::version::{global_bits, JavaTarget};

struct PlainText;

impl JsonEncoder for PlainText {
    fn status(&self, _status: &ServerStatus) -> String {
        String::new()
    }

    fn text_component(&self, text: &str) -> String {
        text.to_owned()
    }
}

fn encode(packet: &ClientboundPacket) -> Vec<u8> {
    encode_clientbound(packet, &PlainText).expect("el servidor sabe codificarlo")
}

fn playing(target: JavaTarget) -> Translator {
    let mut translator = Translator::new(target);
    // Handshake, login y configuración como los hace un cliente.
    let mut handshake = vec![0x00];
    write_varint(&mut handshake, target.protocol());
    write_string(&mut handshake, "localhost");
    handshake.extend_from_slice(&25565u16.to_be_bytes());
    write_varint(&mut handshake, 2);
    translator.serverbound(&handshake).unwrap();
    translator.serverbound(&[0x03]).unwrap(); // LOGIN_ACKNOWLEDGED
    translator.serverbound(&[0x03]).unwrap(); // FINISH_CONFIGURATION
    assert_eq!(translator.phase(), Phase::Play);
    translator
}

fn only(mut packets: Vec<Vec<u8>>) -> Vec<u8> {
    assert_eq!(packets.len(), 1, "se esperaba un paquete");
    packets.remove(0)
}

fn client_id(name: &str) -> u8 {
    id_of(PLAY_CLIENTBOUND_26_1, name).unwrap() as u8
}

#[test]
fn entity_movement_goes_back_to_the_26_2_layout() {
    let mut translator = playing(JavaTarget::V26_2);
    let moved = encode(&ClientboundPacket::MoveEntityPos {
        entity_id: 5,
        delta: (4096, 0, -16),
        on_ground: true,
    });
    // 26.3: id, entidad, banderas (VarInt), deltas. 26.2: id, entidad, deltas, bool.
    assert_eq!(moved, vec![0x36, 5, 1, 0x10, 0x00, 0x00, 0x00, 0xff, 0xf0]);
    let out = only(translator.clientbound(&moved).unwrap());
    assert_eq!(
        out,
        vec![
            client_id("MOVE_ENTITY_POS"),
            5,
            0x10,
            0x00,
            0x00,
            0x00,
            0xff,
            0xf0,
            1
        ]
    );

    let turned = encode(&ClientboundPacket::MoveEntityRot {
        entity_id: 5,
        yaw: 90.0,
        pitch: 0.0,
        on_ground: true,
    });
    let out = only(translator.clientbound(&turned).unwrap());
    assert_eq!(out, vec![client_id("MOVE_ENTITY_ROT"), 5, 64, 0, 1]);

    let synced = encode(&ClientboundPacket::SyncEntityPosition {
        entity_id: 5,
        x: 1.0,
        y: 2.0,
        z: 3.0,
        yaw: 90.0,
        pitch: 0.0,
        on_ground: false,
    });
    let out = only(translator.clientbound(&synced).unwrap());
    let mut expected = vec![client_id("ENTITY_POSITION_SYNC"), 5];
    for value in [1.0f64, 2.0, 3.0, 0.0, 0.0, 0.0] {
        expected.extend_from_slice(&value.to_be_bytes());
    }
    expected.extend_from_slice(&90.0f32.to_be_bytes());
    expected.extend_from_slice(&0.0f32.to_be_bytes());
    expected.push(0);
    assert_eq!(out, expected);
}

#[test]
fn the_login_uses_byte_game_modes_and_drops_the_26_2_flag_for_26_1() {
    for target in [JavaTarget::V26_2, JavaTarget::V26_1] {
        let mut translator = playing(target);
        let login = encode(&ClientboundPacket::PlayLogin {
            entity_id: 7,
            dimension_type_id: 0,
            view_radius: 10,
            dimension: mc_network::domain::dimensions::Dimension::Overworld,
        });
        let out = only(translator.clientbound(&login).unwrap());
        // 26.3 escribe VarInt 1 (creativo) y VarInt 0 (sin modo anterior); el cliente
        // espera byte 1 y byte -1.
        let mut reader = Reader::new(&out);
        assert_eq!(reader.varint().unwrap(), client_id("LOGIN") as i32);
        assert_eq!(reader.i32().unwrap(), 7);
        reader.bool().unwrap();
        // Los tres niveles del servidor (fases 4 y 5).
        assert_eq!(reader.varint().unwrap(), 3);
        assert_eq!(reader.string().unwrap(), "minecraft:overworld");
        assert_eq!(reader.string().unwrap(), "minecraft:the_nether");
        assert_eq!(reader.string().unwrap(), "minecraft:the_end");
        reader.varint().unwrap();
        assert_eq!(reader.varint().unwrap(), 10);
        assert_eq!(reader.varint().unwrap(), 10);
        reader.take(3).unwrap();
        reader.varint().unwrap();
        assert_eq!(reader.string().unwrap(), "minecraft:overworld");
        reader.i64().unwrap();
        assert_eq!(reader.u8().unwrap(), 1, "creativo");
        assert_eq!(reader.u8().unwrap(), 0xff, "sin modo anterior");
        reader.take(3).unwrap();
        reader.varint().unwrap();
        assert_eq!(reader.varint().unwrap(), 63, "nivel del mar");
        let tail = reader.rest().len();
        let expected_tail = if target == JavaTarget::V26_2 { 2 } else { 1 };
        assert_eq!(tail, expected_tail, "{target:?}");
    }
}

#[test]
fn block_updates_and_items_use_the_client_ids() {
    let mut translator = playing(JavaTarget::V26_1);
    let tables = JavaTarget::V26_1.tables();
    // Un estado que cambia de id: el primero de la madera de álamo (nueva en 26.3)
    // cae en abedul; el agua sigue siendo agua.
    let water = 89;
    let update = encode(&ClientboundPacket::BlockUpdate {
        position: BlockCoord::new(1, 64, -2),
        state: water,
    });
    let out = only(translator.clientbound(&update).unwrap());
    let mut reader = Reader::new(&out);
    assert_eq!(reader.varint().unwrap(), client_id("BLOCK_UPDATE") as i32);
    assert_eq!(&reader.take(8).unwrap(), &&update[1..9]);
    let state = reader.varint().unwrap();
    assert_eq!(state, tables.block_states.map(water).unwrap());
    assert_eq!(tables.block_states_from_client.map(state), Some(water));

    let slot = encode(&ClientboundPacket::SetPlayerInventory {
        slot: 40,
        item: ItemStack::one(2),
    });
    let out = only(translator.clientbound(&slot).unwrap());
    assert_eq!(
        out,
        vec![
            client_id("SET_PLAYER_INVENTORY"),
            40,
            1,
            tables.items.map(2).unwrap() as u8,
            0,
            0
        ]
    );
}

#[test]
fn a_chunk_keeps_its_blocks_and_its_light() {
    let mut translator = playing(JavaTarget::V26_2);
    let tables = JavaTarget::V26_2.tables();
    let mut block_states = vec![0; SECTION_COUNT * 4096];
    // Suelo de piedra, hierba y agua en la primera sección.
    for (index, state) in block_states.iter_mut().take(4096).enumerate() {
        *state = [1, 9, 89][index % 3];
    }
    let light = ChunkLight {
        sky: vec![[0xff; 2048]; LIGHT_SECTIONS],
        block: vec![[0; 2048]; LIGHT_SECTIONS],
    };
    let chunk = encode(&ClientboundPacket::LevelChunkWithLight {
        x: 3,
        z: -4,
        biomes: [0; 16],
        block_states: block_states.clone(),
        light,
    });
    let out = only(translator.clientbound(&chunk).unwrap());
    let mut reader = Reader::new(&out);
    assert_eq!(
        reader.varint().unwrap(),
        client_id("LEVEL_CHUNK_WITH_LIGHT") as i32
    );
    assert_eq!(reader.i32().unwrap(), 3);
    assert_eq!(reader.i32().unwrap(), -4);
    // Los mapas de altura (fases 4 y 5) pasan tal cual: tipo y longs.
    let heightmaps = reader.length().unwrap();
    assert!(heightmaps > 0, "con mapas de altura");
    for _ in 0..heightmaps {
        reader.varint().unwrap();
        let longs = reader.length().unwrap();
        reader.take(longs * 8).unwrap();
    }
    let size = reader.length().unwrap();
    let mut sections = Reader::new(reader.take(size).unwrap());
    let blocks = ContainerFormat::blocks(global_bits(tables.block_state_count));
    let biomes = ContainerFormat::biomes(7);
    for section in 0..SECTION_COUNT {
        sections.take(4).unwrap();
        let cells = read_container(&mut sections, blocks).unwrap();
        for (index, cell) in cells.iter().enumerate() {
            let original = block_states[section * 4096 + index];
            assert_eq!(Some(*cell), tables.block_states.map(original));
        }
        read_container(&mut sections, biomes).unwrap();
    }
    assert!(sections.is_empty());
    assert_eq!(reader.varint().unwrap(), 0, "sin entidades de bloque");
    // Máscara de cielo: 26 bits llenos, ahora como un long.
    assert_eq!(reader.varint().unwrap(), 1);
    assert_eq!(reader.i64().unwrap(), (1 << LIGHT_SECTIONS) - 1);
}

#[test]
fn the_teleport_confirmation_carries_the_position_26_3_expects() {
    let mut translator = playing(JavaTarget::V26_2);
    let teleport = encode(&ClientboundPacket::PlayerPosition {
        teleport_id: 3,
        x: 0.5,
        y: 64.0,
        z: 0.5,
        yaw: 90.0,
        pitch: -15.0,
    });
    let out = only(translator.clientbound(&teleport).unwrap());
    assert_eq!(out[0], client_id("PLAYER_POSITION"));
    assert_eq!(&out[1..], &teleport[1..], "mismo formato en 26.2");
    // El cliente 26.2 confirma solo con el id.
    let accepted = only(translator.serverbound(&[0x00, 3]).unwrap());
    let mut expected = vec![0x00, 3];
    for value in [0.5f64, 64.0, 0.5] {
        expected.extend_from_slice(&value.to_be_bytes());
    }
    expected.extend_from_slice(&90.0f32.to_be_bytes());
    expected.extend_from_slice(&(-15.0f32).to_be_bytes());
    assert_eq!(accepted, expected);
}

#[test]
fn new_entities_and_their_item_data_are_translated() {
    let mut translator = playing(JavaTarget::V26_1);
    let tables = JavaTarget::V26_1.tables();
    let uuid = Uuid::from_be_bytes([9; 16]);
    let falling = encode(&ClientboundPacket::AddEntity {
        entity_id: 11,
        uuid,
        entity_type: mc_network::domain::FALLING_ENTITY_TYPE,
        x: 1.0,
        y: 2.0,
        z: 3.0,
        data: 89,
    });
    let out = only(translator.clientbound(&falling).unwrap());
    let mut reader = Reader::new(&out);
    assert_eq!(reader.varint().unwrap(), client_id("ADD_ENTITY") as i32);
    assert_eq!(reader.varint().unwrap(), 11);
    reader.take(16).unwrap();
    assert_eq!(
        reader.varint().unwrap(),
        tables
            .entities
            .map(mc_network::domain::FALLING_ENTITY_TYPE)
            .unwrap()
    );
    reader.take(24 + 1 + 3).unwrap();
    assert_eq!(
        reader.varint().unwrap(),
        tables.block_states.map(89).unwrap()
    );
    assert!(reader.is_empty());

    let item = encode(&ClientboundPacket::SetItemEntity {
        entity_id: 11,
        item: ItemStack::one(2),
    });
    let out = only(translator.clientbound(&item).unwrap());
    assert_eq!(
        out,
        vec![
            client_id("SET_ENTITY_DATA"),
            11,
            8,
            7,
            1,
            tables.items.map(2).unwrap() as u8,
            0,
            0,
            0xff
        ]
    );
}

#[test]
fn unchanged_packets_only_change_their_id() {
    let mut translator = playing(JavaTarget::V26_2);
    for packet in [
        ClientboundPacket::SetHeldSlot { slot: 3 },
        ClientboundPacket::KeepAlive { id: 42 },
        ClientboundPacket::SystemChat {
            text: "hola".to_owned(),
        },
        ClientboundPacket::SetHealth {
            health: 20.0,
            food: 20,
            saturation: 5.0,
        },
        ClientboundPacket::SetTime { total_ticks: 1000 },
        ClientboundPacket::ForgetLevelChunk { x: 1, z: -1 },
    ] {
        let encoded = encode(&packet);
        let out = only(translator.clientbound(&encoded).unwrap());
        assert_eq!(&out[1..], &encoded[1..], "{packet:?}");
        assert_ne!(out[0], encoded[0], "{packet:?}: el id cambia en 26.2");
    }
}

/// Chat de jugador como lo escribe la sesión (`DisguisedChat`). El id coincide en
/// 26.1 y 26.3 (los paquetes nuevos van después); lo que cambia es el índice del
/// registro `minecraft:chat_type`.
#[test]
fn disguised_chat_keeps_the_text_and_remaps_the_chat_type() {
    for target in [JavaTarget::V26_2, JavaTarget::V26_1] {
        let chat_id = id_of(target.play_clientbound(), "DISGUISED_CHAT").unwrap();
        let (_, client_types) = target
            .tables()
            .registries
            .iter()
            .find(|(key, _)| *key == "minecraft:chat_type")
            .unwrap();
        let chat = client_types
            .iter()
            .position(|entry| *entry == "minecraft:chat")
            .unwrap() as i32;
        let say = client_types
            .iter()
            .position(|entry| *entry == "minecraft:say_command")
            .unwrap() as i32;

        // Sin el registro todavía el índice pasa tal cual: en vanilla el orden coincide.
        let mut translator = playing(target);
        let plain = chat_packet(0, None);
        let out = only(translator.clientbound(&plain).unwrap());
        assert_eq!(packet_id(&out), chat_id);
        assert_eq!(chat_holder(&out), 1);
        assert_eq!(chat_parts(&out), chat_parts(&plain));

        // Otro orden en el servidor, y un tipo que el cliente no tiene.
        let mut translator = with_chat_types(
            target,
            &[
                "minecraft:say_command",
                "minecraft:chat",
                "minecraft:custom",
            ],
        );
        let whispered = chat_packet(1, Some("Steve"));
        let out = only(translator.clientbound(&whispered).unwrap());
        assert_eq!(packet_id(&out), chat_id);
        assert_eq!(chat_holder(&out), chat + 1);
        assert_eq!(chat_parts(&out), chat_parts(&whispered));

        let said = chat_packet(0, None);
        let out = only(translator.clientbound(&said).unwrap());
        assert_eq!(chat_holder(&out), say + 1);
        assert_eq!(chat_parts(&out), chat_parts(&said));

        assert!(translator
            .clientbound(&chat_packet(2, None))
            .unwrap()
            .is_empty());
        assert_eq!(translator.dropped.get("DISGUISED_CHAT").copied(), Some(1));
    }
}

/// Configuración con el registro de tipos de chat del servidor, y luego juego.
fn with_chat_types(target: JavaTarget, server_entries: &[&str]) -> Translator {
    let mut translator = Translator::new(target);
    let mut handshake = vec![0x00];
    write_varint(&mut handshake, target.protocol());
    write_string(&mut handshake, "localhost");
    handshake.extend_from_slice(&25565u16.to_be_bytes());
    write_varint(&mut handshake, 2);
    translator.serverbound(&handshake).unwrap();
    translator.serverbound(&[0x03]).unwrap();
    let mut registry = Vec::new();
    write_varint(
        &mut registry,
        id_of(CONFIGURATION_CLIENTBOUND_26_3, "REGISTRY_DATA").unwrap(),
    );
    write_string(&mut registry, "minecraft:chat_type");
    write_varint(&mut registry, server_entries.len() as i32);
    for entry in server_entries {
        write_string(&mut registry, entry);
        registry.push(0);
    }
    assert_eq!(translator.clientbound(&registry).unwrap().len(), 1);
    translator.serverbound(&[0x03]).unwrap();
    assert_eq!(translator.phase(), Phase::Play);
    translator
}

fn chat_packet(chat_type: i32, target: Option<&str>) -> Vec<u8> {
    let mut sender = Text::literal("Alex");
    sender.style.insertion = Some("Alex".to_owned());
    encode(&ClientboundPacket::Server(ServerPacket::DisguisedChat {
        message: Text::literal("hola"),
        chat_type,
        sender,
        target: target.map(Text::literal),
    }))
}

fn packet_id(packet: &[u8]) -> i32 {
    Reader::new(packet).varint().unwrap()
}

fn chat_holder(packet: &[u8]) -> i32 {
    let mut reader = Reader::new(packet);
    reader.varint().unwrap();
    skip_network_nbt(&mut reader).unwrap();
    reader.varint().unwrap()
}

/// Mensaje, nombre y destinatario, sin el id de paquete ni el tipo de chat.
fn chat_parts(packet: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut reader = Reader::new(packet);
    reader.varint().unwrap();
    let message = nbt_bytes(&mut reader);
    reader.varint().unwrap();
    let sender = nbt_bytes(&mut reader);
    let target = reader.rest().to_vec();
    (message, sender, target)
}

fn nbt_bytes(reader: &mut Reader<'_>) -> Vec<u8> {
    let start = reader.position();
    skip_network_nbt(reader).unwrap();
    reader.since(start).to_vec()
}

struct Quiet;

impl CommandSource for Quiet {
    fn permission_level(&self) -> u8 {
        2
    }
}

fn noop(_: &mut Quiet, _: &CommandContext) -> CommandResult {
    Ok(1)
}

fn no_suggestions(_: &Quiet, _: &CommandContext) -> Vec<String> {
    Vec::new()
}

/// El árbol que escribe el dispatcher, con los tipos que usa la sesión.
#[test]
fn the_command_tree_reaches_26_2_and_26_1() {
    let mut dispatcher = CommandDispatcher::<Quiet>::new();
    dispatcher
        .register(literal("say").then(argument("message", ArgumentType::Message).executes(noop)));
    dispatcher.register(
        literal("effect").then(
            argument(
                "effect",
                ArgumentType::Resource {
                    registry: "minecraft:mob_effect",
                },
            )
            .executes(noop),
        ),
    );
    dispatcher.register(
        literal("give").then(argument("count", ArgumentType::integer_range(1, 64)).executes(noop)),
    );
    dispatcher
        .register(literal("tp").then(argument("targets", ArgumentType::players()).executes(noop)));
    dispatcher.register(
        literal("time").then(argument("time", ArgumentType::Time { min: 0 }).executes(noop)),
    );
    dispatcher.register(
        literal("gamemode").then(argument("gamemode", ArgumentType::GameMode).executes(noop)),
    );
    dispatcher
        .register(literal("team").then(argument("color", ArgumentType::TeamColor).executes(noop)));
    dispatcher.register(
        literal("pardon").then(
            argument("targets", ArgumentType::GameProfile)
                .suggests(no_suggestions)
                .executes(noop),
        ),
    );
    let encoded = encode(&ClientboundPacket::Server(ServerPacket::Commands {
        body: dispatcher.wire_body(2),
    }));
    for target in [JavaTarget::V26_2, JavaTarget::V26_1] {
        let mut translator = playing(target);
        let out = only(translator.clientbound(&encoded).unwrap());
        assert_eq!(
            out[0] as i32,
            id_of(target.play_clientbound(), "COMMANDS").unwrap()
        );
        assert_eq!(out, encoded, "{target:?}: estos tipos conservan el id");
    }
}

/// `uuid` baja de puesto y un tipo que solo existe en 26.3 se ve como texto.
#[test]
fn command_argument_ids_follow_the_client_registry() {
    let mut body = vec![4];
    body.extend_from_slice(&[0x00, 3, 1, 2, 3]);
    push_argument(&mut body, "who", 61);
    push_argument(&mut body, "anim", 60);
    push_argument(&mut body, "color", 16);
    body.push(0);
    let encoded = encode(&ClientboundPacket::Server(ServerPacket::Commands { body }));
    for target in [JavaTarget::V26_2, JavaTarget::V26_1] {
        let mut translator = playing(target);
        let out = only(translator.clientbound(&encoded).unwrap());
        let mut reader = Reader::new(&out);
        assert_eq!(
            reader.varint().unwrap(),
            id_of(target.play_clientbound(), "COMMANDS").unwrap()
        );
        assert_eq!(reader.varint().unwrap(), 4);
        assert_eq!(reader.u8().unwrap(), 0);
        assert_eq!(reader.varint().unwrap(), 3);
        reader.varint().unwrap();
        reader.varint().unwrap();
        reader.varint().unwrap();
        assert_eq!(argument_type(&mut reader, "who"), 56);
        assert_eq!(argument_type(&mut reader, "anim"), 5);
        assert_eq!(reader.varint().unwrap(), 1, "string entrecomillado");
        assert_eq!(argument_type(&mut reader, "color"), 16);
        assert_eq!(reader.varint().unwrap(), 0);
        assert!(reader.is_empty());
    }

    let mut unknown = vec![1, 0x02, 0, 1, b'x', 99, 0];
    let encoded = encode(&ClientboundPacket::Server(ServerPacket::Commands {
        body: unknown.split_off(0),
    }));
    let mut translator = playing(JavaTarget::V26_2);
    assert!(translator.clientbound(&encoded).unwrap().is_empty());
    assert_eq!(translator.dropped.get("COMMANDS").copied(), Some(1));
}

fn push_argument(body: &mut Vec<u8>, name: &str, argument_type: i32) {
    body.push(0x02);
    body.push(0);
    write_string(body, name);
    write_varint(body, argument_type);
}

fn argument_type(reader: &mut Reader<'_>, name: &str) -> i32 {
    assert_eq!(reader.u8().unwrap(), 0x02);
    assert_eq!(reader.varint().unwrap(), 0);
    assert_eq!(reader.string().unwrap(), name);
    reader.varint().unwrap()
}
