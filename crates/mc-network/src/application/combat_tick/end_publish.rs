// Anuncia la pelea del End: cuerpos, golpes, bloques, sonidos y la experiencia.

use crate::domain::dimensions::end_fight::{self, EndEvents};

fn publish_end<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    events: &EndEvents,
) {
    for body in &events.spawn {
        send(broadcaster, encoder, &end_fight::spawn_packet(body));
    }
    for item in &events.data {
        send(broadcaster, encoder, &end_fight::datum_packet(item));
    }
    for note in &events.boss {
        send(broadcaster, encoder, &end_fight::boss_packet(*note));
    }
    for body in &events.sync {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::SyncEntityPosition {
                entity_id: body.entity_id,
                x: body.x,
                y: body.y,
                z: body.z,
                yaw: body.yaw,
                pitch: body.pitch,
                on_ground: false,
            },
        );
        if body.entity_type == end_fight::DRAGON_TYPE {
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::RotateHead {
                    entity_id: body.entity_id,
                    yaw: body.yaw,
                },
            );
        } else if body.entity_type == end_fight::FIREBALL_TYPE {
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::Combat(CombatPacket::Motion {
                    entity_id: body.entity_id,
                    velocity: (body.vx, body.vy, body.vz),
                }),
            );
        }
    }
    if !events.remove.is_empty() {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::RemoveEntities {
                ids: events.remove.clone(),
            },
        );
    }
    for entity_id in &events.hurt {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::HurtAnimation {
                entity_id: *entity_id,
                yaw: 0.0,
            }),
        );
    }
    for &(position, state) in &events.blocks {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::BlockUpdate { position, state },
        );
    }
    for hit in &events.damage {
        let mut damage = PlayerDamage::new(hit.amount, hit.message.to_owned()).with_kind(hit.kind);
        damage.from_mob = true;
        damage.source = Some(hit.at);
        players.enqueue_damage(hit.player_id, damage);
    }
    for push in &events.push {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::Motion {
                entity_id: push.player_id,
                velocity: (push.vx, push.vy, push.vz),
            }),
        );
    }
    for &(name, x, y, z) in &events.sounds {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::Sound {
                name,
                source: combat_packets::SoundSource::Hostile,
                position: (x, y, z),
                volume: 8.0,
                pitch: 1.0,
                seed: 0,
            }),
        );
    }
    for &(event, position, data) in &events.level_events {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::LevelEvent {
                event,
                position,
                data,
            }),
        );
    }
    for &(event, position, data) in &events.global_level_events {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::GlobalLevelEvent {
                event,
                position,
                data,
            }),
        );
    }
    for &(particle, position, spread, speed, count) in &events.particles {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::Combat(CombatPacket::Particles {
                particle,
                position,
                spread,
                speed,
                count,
            }),
        );
    }
    for &position in &events.gateway_beams {
        if let Some(block) = crate::domain::block_state::by_name("end_gateway") {
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::Progression(
                    crate::domain::progression_packets::ProgressionPacket::BlockEvent {
                        position,
                        action: 1,
                        param: 0,
                        block: block.index() as i32,
                    },
                ),
            );
        }
    }
    if let Some((x, y, z, points)) = events.xp {
        award(world, players, broadcaster, encoder, (x, y, z), points);
    }
}
