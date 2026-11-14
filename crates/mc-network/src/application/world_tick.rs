use crate::application::codec::{frame, packet};
use crate::domain::{ClientboundPacket, DropEvents};
use crate::ports::{Broadcaster, JsonEncoder};

/// Anuncia a todos los clientes lo que el tick del mundo hizo con los objetos del suelo.
pub fn publish_drop_events<B: Broadcaster, E: JsonEncoder>(
    broadcaster: &B,
    encoder: &E,
    events: &DropEvents,
) {
    for motion in &events.relative {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::MoveEntityPos {
                entity_id: motion.entity_id,
                delta: motion.delta,
                on_ground: motion.on_ground,
            },
        );
    }
    for motion in &events.absolute {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::SyncEntityPosition {
                entity_id: motion.entity_id,
                x: motion.x,
                y: motion.y,
                z: motion.z,
                yaw: 0.0,
                pitch: 0.0,
                on_ground: motion.on_ground,
            },
        );
    }
    for (entity_id, item) in &events.stacks {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::SetItemEntity {
                entity_id: *entity_id,
                item: *item,
            },
        );
    }
    if !events.removed.is_empty() {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::RemoveEntities {
                ids: events.removed.clone(),
            },
        );
    }
}

fn send<B: Broadcaster, E: JsonEncoder>(
    broadcaster: &B,
    encoder: &E,
    packet_value: &ClientboundPacket,
) {
    if let Ok(payload) = packet::encode_clientbound(packet_value, encoder) {
        broadcaster.broadcast(frame::encode(&payload));
    }
}
