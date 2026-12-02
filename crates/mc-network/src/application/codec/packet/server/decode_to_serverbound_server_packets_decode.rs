
/// Lee un paquete del cliente de los que maneja el servidor multijugador. `None` si el
/// id no es de los suyos.
pub fn decode(
    state: ProtocolState,
    id: i32,
    reader: &mut Reader,
) -> Result<Option<ServerboundServerPacket>, CodecError> {
    let packet = match (state, id) {
        (ProtocolState::Play, SB_COMMAND_SUGGESTION) => {
            ServerboundServerPacket::CommandSuggestion {
                id: reader.read_varint()?,
                command: reader.read_string(MAX_SUGGESTION_COMMAND)?,
            }
        }
        (ProtocolState::Play, SB_CHUNK_BATCH_RECEIVED) => {
            ServerboundServerPacket::ChunkBatchReceived {
                chunks_per_tick: reader.read_f32()?,
            }
        }
        (ProtocolState::Play, SB_CUSTOM_PAYLOAD)
        | (ProtocolState::Configuration, SB_CONFIG_CUSTOM_PAYLOAD) => {
            let channel = reader.read_string(MAX_IDENTIFIER)?;
            let data = reader.read_rest();
            if data.len() > MAX_CLIENT_PAYLOAD {
                return Err(CodecError::FrameTooLarge(data.len()));
            }
            ServerboundServerPacket::CustomPayload {
                channel,
                data: data.to_vec(),
            }
        }
        (ProtocolState::Play, SB_CHANGE_GAME_MODE) => ServerboundServerPacket::ChangeGameMode {
            mode: reader.read_varint()?,
        },
        (ProtocolState::Play, SB_CHAT_ACK) => ServerboundServerPacket::ChatAck {
            offset: reader.read_varint()?,
        },
        (ProtocolState::Play, SB_CLIENT_TICK_END) => ServerboundServerPacket::ClientTickEnd,
        _ => return Ok(None),
    };
    Ok(Some(packet))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::server_packets::PlayerInfoUpdate;
    use crate::domain::Uuid;
    use mc_commands::domain::text::Text;

    fn encoded(packet: ServerPacket) -> Vec<u8> {
        let mut out = Vec::new();
        encode(&packet, &mut out);
        out
    }

    #[test]
    fn commands_and_suggestions_use_the_26_3_ids() {
        assert_eq!(
            encoded(ServerPacket::Commands {
                body: vec![1, 0, 0, 0]
            }),
            vec![0x10, 1, 0, 0, 0]
        );
        let suggestions = encoded(ServerPacket::CommandSuggestions {
            id: 7,
            start: 10,
            length: 2,
            matches: vec!["ab".to_owned()],
        });
        assert_eq!(suggestions, vec![0x0f, 7, 10, 2, 1, 2, b'a', b'b', 0]);
    }

    #[test]
    fn system_and_disguised_chat_carry_components() {
        let system = encoded(ServerPacket::SystemMessage {
            message: Text::literal("hi"),
            overlay: true,
        });
        assert_eq!(system, vec![0x7c, 8, 0, 2, b'h', b'i', 1]);
        let chat = encoded(ServerPacket::DisguisedChat {
            message: Text::literal("a"),
            chat_type: 0,
            sender: Text::literal("S"),
            target: None,
        });
        assert_eq!(chat, vec![0x21, 8, 0, 1, b'a', 1, 8, 0, 1, b'S', 0]);
    }

    #[test]
    fn player_info_update_writes_only_the_requested_actions() {
        let entry = PlayerInfoUpdate {
            uuid: Uuid::from_u128(1),
            name: "x".to_owned(),
            game_mode: 3,
            listed: true,
            latency: 150,
            display_name: None,
        };
        let packet = encoded(ServerPacket::PlayerInfoUpdate {
            actions: info_actions::UPDATE_GAME_MODE | info_actions::UPDATE_LATENCY,
            entries: vec![entry],
        });
        let mut expected = vec![0x47, 0x14, 1];
        expected.extend_from_slice(&1u128.to_be_bytes());
        expected.extend_from_slice(&[3, 0x96, 0x01]);
        assert_eq!(packet, expected);
    }

    #[test]
    fn section_updates_pack_the_section_and_each_change() {
        let packet = encoded(ServerPacket::SectionBlocksUpdate {
            section: (1, -1, 2),
            changes: vec![(0x123, 9)],
        });
        assert_eq!(packet[0], 0x56);
        let packed = i64::from_be_bytes(packet[1..9].try_into().unwrap());
        assert_eq!(packed >> 42, 1);
        assert_eq!((packed << 22) >> 42, 2);
        assert_eq!((packed << 44) >> 44, -1);
        assert_eq!(packet[9], 1);
        // (9 << 12) | 0x123 = 0x9123 en VarLong.
        assert_eq!(&packet[10..], &[0xa3, 0xa2, 0x02]);
    }

    #[test]
    fn titles_bossbars_teams_and_scores_encode() {
        assert_eq!(
            encoded(ServerPacket::SetTitlesAnimation {
                fade_in: 10,
                stay: 70,
                fade_out: 20
            }),
            vec![0x75, 0, 0, 0, 10, 0, 0, 0, 70, 0, 0, 0, 20]
        );
        assert_eq!(
            encoded(ServerPacket::ClearTitles { reset: true }),
            vec![0x0e, 1]
        );
        let bar = encoded(ServerPacket::BossEvent {
            uuid: Uuid::from_u128(0),
            operation: BossEventOperation::UpdateProgress(0.5),
        });
        assert_eq!(bar[0], 0x09);
        assert_eq!(bar[17], 2);
        assert_eq!(&bar[18..], &0.5f32.to_be_bytes());
        let team = encoded(ServerPacket::SetPlayerTeam {
            name: "r".to_owned(),
            action: TeamAction::Join(vec!["S".to_owned()]),
        });
        assert_eq!(team, vec![0x6f, 1, b'r', 3, 1, 1, b'S']);
        let score = encoded(ServerPacket::SetScore {
            holder: "S".to_owned(),
            objective: "k".to_owned(),
            value: 5,
        });
        assert_eq!(score, vec![0x70, 1, b'S', 1, b'k', 5, 0, 0]);
        let display = encoded(ServerPacket::SetDisplayObjective {
            slot: 1,
            objective: "k".to_owned(),
        });
        assert_eq!(display, vec![0x64, 1, 1, b'k']);
        assert_eq!(
            encoded(ServerPacket::EntityEvent {
                entity_id: 3,
                event: 28
            }),
            vec![0x22, 0, 0, 0, 3, 28]
        );
    }

    #[test]
    fn serverbound_server_packets_decode() {
        let mut payload = vec![7];
        payload.push(3);
        payload.extend_from_slice(b"/tp");
        let mut reader = Reader::new(&payload);
        assert_eq!(
            decode(ProtocolState::Play, SB_COMMAND_SUGGESTION, &mut reader).unwrap(),
            Some(ServerboundServerPacket::CommandSuggestion {
                id: 7,
                command: "/tp".to_owned()
            })
        );
        let batch = 9.5f32.to_be_bytes();
        let mut reader = Reader::new(&batch);
        assert_eq!(
            decode(ProtocolState::Play, SB_CHUNK_BATCH_RECEIVED, &mut reader).unwrap(),
            Some(ServerboundServerPacket::ChunkBatchReceived {
                chunks_per_tick: 9.5
            })
        );
        let mut brand = vec![15];
        brand.extend_from_slice(b"minecraft:brand");
        brand.extend_from_slice(&[7, b'v', b'a', b'n', b'i', b'l', b'l', b'a']);
        let mut reader = Reader::new(&brand);
        assert_eq!(
            decode(
                ProtocolState::Configuration,
                SB_CONFIG_CUSTOM_PAYLOAD,
                &mut reader
            )
            .unwrap(),
            Some(ServerboundServerPacket::CustomPayload {
                channel: "minecraft:brand".to_owned(),
                data: vec![7, b'v', b'a', b'n', b'i', b'l', b'l', b'a'],
            })
        );
        let mut reader = Reader::new(&[]);
        assert_eq!(
            decode(ProtocolState::Play, 0x7f, &mut reader).unwrap(),
            None
        );
    }
}
