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
include!("server_packets/unchanged_packets_only_change_to_argument_type.rs");
