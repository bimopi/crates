mod combat;
mod decode;
mod encode;
pub mod progression;
mod server;

pub use decode::{decode_clientbound, decode_clientbound_id, decode_serverbound, Decoded};
pub use encode::encode_clientbound;

#[cfg(test)]
mod tests {
    use super::super::position;
    use super::*;
    use crate::domain::{
        BlockCoord, ClientboundPacket, ItemStack, ProtocolState, ServerboundPacket,
    };
    use crate::ports::JsonEncoder;

    struct UnusedEncoder;

    impl JsonEncoder for UnusedEncoder {
        fn status(&self, _status: &crate::domain::ServerStatus) -> String {
            String::new()
        }

        fn text_component(&self, text: &str) -> String {
            text.to_owned()
        }
    }

    #[test]
    fn held_slot_and_creative_slot_use_the_26_3_ids() {
        let encoded =
            encode_clientbound(&ClientboundPacket::SetHeldSlot { slot: 3 }, &UnusedEncoder)
                .unwrap();
        assert_eq!(encoded, vec![0x6b, 3]);

        let forget = encode_clientbound(
            &ClientboundPacket::ForgetLevelChunk { x: 1, z: -1 },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(
            forget,
            vec![0x26, 0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x01]
        );

        let moved = encode_clientbound(
            &ClientboundPacket::MoveEntityPos {
                entity_id: 5,
                delta: (4096, 0, -16),
                on_ground: true,
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(moved, vec![0x36, 5, 1, 0x10, 0x00, 0x00, 0x00, 0xff, 0xf0]);

        let turned = encode_clientbound(
            &ClientboundPacket::MoveEntityRot {
                entity_id: 5,
                yaw: 90.0,
                pitch: 0.0,
                on_ground: true,
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(turned, vec![0x39, 5, 1, 64, 0]);

        let head = encode_clientbound(
            &ClientboundPacket::RotateHead {
                entity_id: 5,
                yaw: 90.0,
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(head, vec![0x55, 5, 64]);

        let equipped = encode_clientbound(
            &ClientboundPacket::SetEquipment {
                entity_id: 5,
                slots: vec![(0, ItemStack::of(2))],
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(equipped, vec![0x68, 5, 0, 64, 2, 0, 0]);

        let health = encode_clientbound(
            &ClientboundPacket::SetHealth {
                health: 20.0,
                food: 20,
                saturation: 5.0,
            },
            &UnusedEncoder,
        )
        .unwrap();
        let mut expected_health = vec![0x6a];
        expected_health.extend_from_slice(&20.0f32.to_be_bytes());
        expected_health.push(20);
        expected_health.extend_from_slice(&5.0f32.to_be_bytes());
        assert_eq!(health, expected_health);

        let shown = encode_clientbound(
            &ClientboundPacket::SetItemEntity {
                entity_id: 5,
                item: ItemStack::one(2),
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(shown, vec![0x65, 5, 8, 7, 1, 2, 0, 0, 0xff]);

        let decoded = decode_serverbound(ProtocolState::Play, &[0x36, 0x00, 0x04]).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::SetCarriedItem { slot: 4 })
        );

        let mut creative = vec![0x39, 0x00, 36];
        creative.extend_from_slice(&[64, 2, 0, 0]);
        let decoded = decode_serverbound(ProtocolState::Play, &creative).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::SetCreativeSlot {
                slot: 36,
                item: ItemStack::of(2),
            })
        );
    }

    #[test]
    fn container_click_decodes_its_five_fields() {
        let payload = [0x12, 0x00, 0x07, 0x00, 0x24, 0x00, 0x00];
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::ContainerClick {
                container_id: 0,
                state_id: 7,
                slot: 36,
                button: 0,
                click_type: 0,
            })
        );
    }

    #[test]
    fn container_close_decodes_its_container_id() {
        let decoded = decode_serverbound(ProtocolState::Play, &[0x13, 0x00]).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::ContainerClose { container_id: 0 })
        );
    }

    #[test]
    fn use_item_decodes_the_hand() {
        let payload = [0x43, 0x01, 0x07, 0, 0, 0, 0, 0, 0, 0, 0];
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::UseItem {
                hand: 1,
                yaw: 0.0,
                pitch: 0.0,
                sequence: 7,
            })
        );

        let mut payload = vec![0x43, 0x00, 0x00];
        payload.extend_from_slice(&90.0f32.to_be_bytes());
        payload.extend_from_slice(&(-45.0f32).to_be_bytes());
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::UseItem {
                hand: 0,
                yaw: 90.0,
                pitch: -45.0,
                sequence: 0,
            })
        );
    }

    #[test]
    fn use_item_on_decodes_the_clicked_face_and_height() {
        let position = BlockCoord::new(1, 64, -2);
        let mut payload = vec![0x42, 0x00];
        payload.extend_from_slice(&position::pack(position).to_be_bytes());
        payload.push(0x01); // dirección: arriba
        payload.extend_from_slice(&0.25f32.to_be_bytes()); // clickX
        payload.extend_from_slice(&0.75f32.to_be_bytes()); // clickY -> hit_y
        payload.extend_from_slice(&0.5f32.to_be_bytes()); // clickZ
        payload.push(0x01); // inside
        payload.push(0x00); // world border
        payload.push(0x07); // secuencia
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::UseItemOn {
                position,
                direction: 1,
                hit_y: 0.75,
                sequence: 7,
            })
        );
    }

    #[test]
    fn client_information_decodes_the_view_distance() {
        // "es_es" (cadena con longitud 5) y distancia de vista 12.
        let payload = [0x0e, 0x05, b'e', b's', b'_', b'e', b's', 12];
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::ClientInformation { view_distance: 12 })
        );
        let configuring = [0x00, 0x02, b'e', b'n', 8];
        let decoded = decode_serverbound(ProtocolState::Configuration, &configuring).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::ClientInformation { view_distance: 8 })
        );
    }

    #[test]
    fn chunk_cache_radius_uses_the_26_3_id() {
        let encoded = encode_clientbound(
            &ClientboundPacket::SetChunkCacheRadius { radius: 10 },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(encoded, vec![0x61, 10]);
    }
    #[test]
    fn simulation_distance_and_border_use_the_26_3_ids() {
        let encoded = encode_clientbound(
            &ClientboundPacket::SetSimulationDistance { distance: 10 },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(encoded, vec![0x71, 10]);
        let encoded = encode_clientbound(
            &ClientboundPacket::InitializeBorder {
                center_x: 0.0,
                center_z: 0.0,
                size: 59_999_968.0,
                absolute_max_size: 29_999_984,
                warning_blocks: 5,
                warning_time: 300,
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(encoded[0], 0x2c);
        assert_eq!(&encoded[17..25], &59_999_968.0f64.to_be_bytes());
        assert_eq!(&encoded[25..33], &59_999_968.0f64.to_be_bytes());
        // lerpTime 0, máximo 29999984 en varint, avisos 5 y 300.
        assert_eq!(&encoded[33..], &[0, 0xF0, 0x86, 0xA7, 0x0E, 5, 0xAC, 0x02]);
    }

    #[test]
    fn accept_teleportation_decodes_its_id() {
        let decoded = decode_serverbound(ProtocolState::Play, &[0x00, 0x07]).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::AcceptTeleportation { id: 7 })
        );
    }

    #[test]
    fn player_position_carries_the_current_rotation() {
        let encoded = encode_clientbound(
            &ClientboundPacket::PlayerPosition {
                teleport_id: 3,
                x: 0.5,
                y: 64.0,
                z: 0.5,
                yaw: 90.0,
                pitch: -15.0,
            },
            &UnusedEncoder,
        )
        .unwrap();
        // id, posición (3 f64), delta (3 f64), yaw y pitch (f32) y flags absolutos.
        assert_eq!(encoded[0], 0x49);
        let yaw_at = 1 + 1 + 24 + 24;
        assert_eq!(&encoded[yaw_at..yaw_at + 4], &90.0f32.to_be_bytes());
        assert_eq!(&encoded[yaw_at + 4..yaw_at + 8], &(-15.0f32).to_be_bytes());
        assert_eq!(&encoded[yaw_at + 8..], &0i32.to_be_bytes());
    }

    #[test]
    fn cursor_item_uses_the_26_3_id() {
        let encoded = encode_clientbound(
            &ClientboundPacket::SetCursorItem {
                item: ItemStack::of(2),
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(encoded, vec![0x62, 64, 2, 0, 0]);
    }

    #[test]
    fn player_inventory_uses_the_26_3_id() {
        let encoded = encode_clientbound(
            &ClientboundPacket::SetPlayerInventory {
                slot: 40,
                item: ItemStack::one(2),
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(encoded, vec![0x6e, 40, 1, 2, 0, 0]);
    }

    #[test]
    fn light_update_writes_the_four_masks_and_only_the_sky_data() {
        use crate::domain::light::{ChunkLight, LIGHT_SECTIONS};

        let light = ChunkLight {
            sky: vec![[0xff; 2048]; LIGHT_SECTIONS],
            block: vec![[0; 2048]; LIGHT_SECTIONS],
        };
        let encoded = encode_clientbound(
            &ClientboundPacket::LightUpdate { x: 0, z: 0, light },
            &UnusedEncoder,
        )
        .unwrap();
        // id 0x31, x y z en VarInt, y las cuatro máscaras: cielo lleno, bloque
        // vacío, cielo vacío vacío y bloque vacío con las 26 secciones.
        let prefix = [
            0x31, 0x00, 0x00, 0x04, 0xff, 0xff, 0xff, 0x03, 0x00, 0x00, 0x04, 0xff, 0xff, 0xff,
            0x03, 0x1a,
        ];
        assert_eq!(&encoded[..prefix.len()], &prefix);
        assert_eq!(
            encoded.len(),
            prefix.len() + LIGHT_SECTIONS * (2 + 2048) + 1
        );
        let mut at = prefix.len();
        for _ in 0..LIGHT_SECTIONS {
            // varint(2048) y los 2048 bytes de la sección de cielo.
            assert_eq!(&encoded[at..at + 2], &[0x80, 0x10]);
            assert!(encoded[at + 2..at + 2 + 2048]
                .iter()
                .all(|byte| *byte == 0xff));
            at += 2 + 2048;
        }
        // La lista de bloque va vacía.
        assert_eq!(encoded[at], 0x00);
    }

    #[test]
    fn equipment_slots_set_the_continuation_bit() {
        let encoded = encode_clientbound(
            &ClientboundPacket::SetEquipment {
                entity_id: 5,
                slots: vec![(0, ItemStack::of(2)), (1, ItemStack::one(3))],
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(encoded[2] & 0x80, 0x80);
        assert_eq!(encoded, vec![0x68, 5, 0x80, 64, 2, 0, 0, 1, 1, 3, 0, 0]);
    }

    #[test]
    fn respawn_lleva_la_dimensión_y_los_datos_que_se_conservan() {
        use crate::domain::dimensions::Dimension;

        let encoded = encode_clientbound(
            &ClientboundPacket::Respawn {
                dimension_type_id: 2,
                dimension: Dimension::Nether,
                game_mode: 0,
                data_to_keep: 3,
            },
            &UnusedEncoder,
        )
        .unwrap();
        let mut expected = vec![0x54, 2, 20];
        expected.extend_from_slice(b"minecraft:the_nether");
        expected.extend_from_slice(&[0; 8]);
        // Modo, sin modo anterior, ni depuración ni plano, sin lugar de muerte,
        // enfriamiento 0, nivel del mar 32 y los datos que se conservan.
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 32, 3]);
        assert_eq!(encoded, expected);
    }

    #[test]
    fn la_entrada_anuncia_los_tres_niveles() {
        use crate::domain::dimensions::Dimension;

        let encoded = encode_clientbound(
            &ClientboundPacket::PlayLogin {
                entity_id: 1,
                dimension_type_id: 0,
                view_radius: 10,
                dimension: Dimension::End,
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(&encoded[..7], &[0x32, 0, 0, 0, 1, 0, 3]);
        let text = String::from_utf8_lossy(&encoded);
        assert!(text.contains("minecraft:overworld"));
        assert!(text.contains("minecraft:the_nether"));
        // Las dos booleanas finales (modo en línea y chat seguro) y antes el mar a 0.
        assert_eq!(&encoded[encoded.len() - 3..], &[0, 0, 0]);
        assert_eq!(text.matches("minecraft:the_end").count(), 2);
    }

    #[test]
    fn clientbound_packets_survive_encode_and_decode() {
        let block = ClientboundPacket::BlockUpdate {
            position: BlockCoord::new(3, 70, -9),
            state: 42,
        };
        let payload = encode_clientbound(&block, &UnusedEncoder).unwrap();
        assert_eq!(decode_clientbound(&payload).unwrap(), Some(block));

        let position = ClientboundPacket::PlayerPosition {
            teleport_id: 7,
            x: 1.5,
            y: 64.0,
            z: -3.25,
            yaw: 90.0,
            pitch: -12.5,
        };
        let payload = encode_clientbound(&position, &UnusedEncoder).unwrap();
        assert_eq!(decode_clientbound(&payload).unwrap(), Some(position));

        let time = ClientboundPacket::SetTime {
            total_ticks: 12_345,
        };
        let payload = encode_clientbound(&time, &UnusedEncoder).unwrap();
        assert_eq!(decode_clientbound(&payload).unwrap(), Some(time));

        // Un id que no se traduce no es un error.
        assert_eq!(decode_clientbound(&[0x7f]).unwrap(), None);
    }
}
