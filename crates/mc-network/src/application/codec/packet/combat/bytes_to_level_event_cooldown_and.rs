
#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::combat::packets::SoundSource;
    use crate::domain::Uuid;

    fn bytes(packet: CombatPacket) -> Vec<u8> {
        let mut out = Vec::new();
        encode(&packet, &mut out).unwrap();
        out
    }

    #[test]
    fn attack_interact_punch_and_sprint_decode() {
        let mut reader = Reader::new(&[0x05]);
        assert_eq!(
            decode(ATTACK, &mut reader).unwrap().unwrap(),
            CombatAction::Attack { entity_id: 5 }
        );
        let mut reader = Reader::new(&[0x07, 0x01, 0x00, 0x01]);
        assert_eq!(
            decode(INTERACT, &mut reader).unwrap().unwrap(),
            CombatAction::Interact {
                entity_id: 7,
                hand: 1,
                location: (0.0, 0.0, 0.0),
                sneaking: true,
            }
        );
        let mut reader = Reader::new(&[]);
        assert_eq!(
            decode(PUNCH, &mut reader).unwrap().unwrap(),
            CombatAction::Punch
        );
        let mut reader = Reader::new(&[0x09, 0x01, 0x00]);
        assert_eq!(
            decode(PLAYER_COMMAND, &mut reader).unwrap().unwrap(),
            CombatAction::PlayerCommand { action: 1, data: 0 }
        );
        assert!(decode(0x50, &mut Reader::new(&[])).is_none());
    }

    #[test]
    fn lp_vec3_round_trips_like_vanilla() {
        for vector in [
            (0.0, 0.0, 0.0),
            (0.4, 0.4, -0.25),
            (1.5, -0.08, 0.0),
            (-6.0, 3.0, 2.0),
        ] {
            let mut out = Vec::new();
            write_lp_vec3(&mut out, vector);
            let back = read_lp_vec3(&mut Reader::new(&out)).unwrap();
            let scale = vector
                .0
                .abs()
                .max(vector.1.abs())
                .max(vector.2.abs())
                .ceil()
                .max(1.0);
            let tolerance = scale * 2.0 / 32766.0;
            assert!(
                (back.0 - vector.0).abs() <= tolerance,
                "{vector:?} -> {back:?}"
            );
            assert!(
                (back.1 - vector.1).abs() <= tolerance,
                "{vector:?} -> {back:?}"
            );
            assert!(
                (back.2 - vector.2).abs() <= tolerance,
                "{vector:?} -> {back:?}"
            );
        }
        let mut zero = Vec::new();
        write_lp_vec3(&mut zero, (0.0, 0.0, 0.0));
        assert_eq!(zero, vec![0]);
        // Escala 1, todos los ejes a 0: 0x3fff en cada campo de 15 bits más la escala.
        let mut unit = Vec::new();
        write_lp_vec3(&mut unit, (1.0, 0.0, 0.0));
        assert_eq!(unit.len(), 6);
        assert_eq!(unit[0] & 7, 1);
    }

    #[test]
    fn hurt_swing_and_animate_bytes() {
        let mut expected = vec![0x2b, 5];
        expected.extend_from_slice(&90f32.to_be_bytes());
        assert_eq!(
            bytes(CombatPacket::HurtAnimation {
                entity_id: 5,
                yaw: 90.0
            }),
            expected
        );
        assert_eq!(
            bytes(CombatPacket::Swing {
                entity_id: 5,
                hand: 0,
                kind: 1,
                duration: 6
            }),
            vec![0x7b, 5, 0, 1, 6]
        );
        assert_eq!(
            bytes(CombatPacket::Animate {
                entity_id: 5,
                action: 1
            }),
            vec![0x02, 5, 1]
        );
        assert_eq!(
            bytes(CombatPacket::EntityEvent {
                entity_id: 300,
                event: 3
            }),
            vec![0x22, 0, 0, 1, 44, 3]
        );
    }

    #[test]
    fn damage_event_offsets_the_optional_entities() {
        assert_eq!(
            bytes(CombatPacket::DamageEvent {
                entity_id: 5,
                damage_type: 30,
                cause_id: Some(7),
                direct_id: None,
                position: None,
            }),
            vec![0x19, 5, 30, 8, 0, 0]
        );
    }

    #[test]
    fn experience_effects_and_kill_bytes() {
        let mut expected = vec![0x69];
        expected.extend_from_slice(&0.5f32.to_be_bytes());
        expected.extend_from_slice(&[3, 20]);
        assert_eq!(
            bytes(CombatPacket::Experience {
                progress: 0.5,
                level: 3,
                total: 20
            }),
            expected
        );
        assert_eq!(
            bytes(CombatPacket::UpdateEffect {
                entity_id: 5,
                effect: 9,
                amplifier: 1,
                duration: 100,
                flags: 6
            }),
            vec![0x87, 0x01, 5, 9, 1, 100, 6]
        );
        assert_eq!(
            bytes(CombatPacket::RemoveEffect {
                entity_id: 5,
                effect: 9
            }),
            vec![0x4f, 5, 9]
        );
        let kill = bytes(CombatPacket::CombatKill {
            player_id: 5,
            message: "x".into(),
        });
        assert_eq!(&kill[..2], &[0x45, 5]);
        assert_eq!(&kill[2..], nbt::text_compound("x").as_slice());
    }

    #[test]
    fn sound_uses_a_direct_holder_and_eighths_of_a_block() {
        let packet = bytes(CombatPacket::Sound {
            name: "minecraft:a",
            source: SoundSource::Players,
            position: (1.0, 2.0, -0.5),
            volume: 1.0,
            pitch: 1.0,
            seed: 0,
        });
        let mut expected = vec![0x77, 0, 11];
        expected.extend_from_slice(b"minecraft:a");
        expected.push(0);
        expected.push(7);
        expected.extend_from_slice(&8i32.to_be_bytes());
        expected.extend_from_slice(&16i32.to_be_bytes());
        expected.extend_from_slice(&(-4i32).to_be_bytes());
        expected.extend_from_slice(&1f32.to_be_bytes());
        expected.extend_from_slice(&1f32.to_be_bytes());
        expected.extend_from_slice(&0i64.to_be_bytes());
        assert_eq!(packet, expected);
    }

    #[test]
    fn entity_data_motion_and_spawn_bytes() {
        let data = bytes(CombatPacket::EntityData {
            entity_id: 5,
            values: vec![(16, DataValue::Int(1)), (18, DataValue::Bool(true))],
        });
        assert_eq!(data, vec![0x65, 5, 16, 1, 1, 18, 8, 1, 0xff]);
        let still = bytes(CombatPacket::Motion {
            entity_id: 5,
            velocity: (0.0, 0.0, 0.0),
        });
        assert_eq!(still, vec![0x67, 5, 0]);
        let spawn = bytes(CombatPacket::Spawn {
            entity_id: 5,
            uuid: Uuid::from_u128(1),
            entity_type: 6,
            position: (0.0, 0.0, 0.0),
            velocity: (0.0, 0.0, 0.0),
            yaw: 90.0,
            pitch: 0.0,
            data: 2,
        });
        assert_eq!(spawn[0], 0x01);
        assert_eq!(spawn.len(), 1 + 1 + 16 + 1 + 24 + 1 + 3 + 1);
        assert_eq!(&spawn[spawn.len() - 4..], &[0, 64, 64, 2]);
    }

    #[test]
    fn level_event_cooldown_and_explode_bytes() {
        let event = bytes(CombatPacket::LevelEvent {
            event: 2001,
            position: crate::domain::BlockCoord::new(0, 0, 0),
            data: 1,
        });
        let mut expected = vec![0x2f];
        expected.extend_from_slice(&2001i32.to_be_bytes());
        expected.extend_from_slice(&0i64.to_be_bytes());
        expected.extend_from_slice(&1i32.to_be_bytes());
        expected.push(0);
        assert_eq!(event, expected);
        let cooldown = bytes(CombatPacket::Cooldown {
            group: "minecraft:shield",
            ticks: 100,
        });
        assert_eq!(&cooldown[..2], &[0x16, 16]);
        assert_eq!(cooldown[cooldown.len() - 1], 100);
        let boom = bytes(CombatPacket::Explode {
            center: (0.0, 64.0, 0.0),
            radius: 3.0,
            block_count: 0,
        });
        assert_eq!(boom[0], 0x24);
        assert_eq!(boom[boom.len() - 1], 1);
    }
}
