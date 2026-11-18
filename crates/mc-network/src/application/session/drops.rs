impl<'a, T, P, E, R, B, D, S> Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{
    fn spawn_drop(&mut self, position: BlockCoord, stack: ItemStack) -> Result<(), SessionError> {
        self.spawn_drop_with_delay(position, stack, None)
    }

    fn spawn_drop_with_delay(&mut self, position: BlockCoord, stack: ItemStack, delay: Option<u32>) -> Result<(), SessionError> {
        let entity_id = self.entities.allocate_entity_id();
        let drop = GroundDrop::new(
            entity_id,
            Uuid::from_u128(0xD000_0000_0000_0000 | u128::from(entity_id as u32)),
            f64::from(position.x) + 0.5,
            f64::from(position.y) + 0.5,
            f64::from(position.z) + 0.5,
            stack,
        );
        let drop = match delay {
            Some(ticks) => drop.with_pickup_delay(ticks),
            None => drop,
        };
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .spawn_drop(drop);
        self.broadcast_drop(drop)?;
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .reveal_drop(drop.entity_id);
        Ok(())
    }

    fn broadcast_drop(&mut self, drop: GroundDrop) -> Result<(), SessionError> {
        self.broadcast_packet(&ClientboundPacket::AddEntity {
            entity_id: drop.entity_id,
            uuid: drop.uuid,
            entity_type: survival::ITEM_ENTITY_TYPE,
            x: drop.x,
            y: drop.y,
            z: drop.z,
            data: 0,
        })?;
        self.broadcast_packet(&ClientboundPacket::SetItemEntity {
            entity_id: drop.entity_id,
            item: drop.stack,
        })
    }

    fn send_existing_drops(&mut self) -> Result<(), SessionError> {
        let drops = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drops()
            .to_vec();
        for drop in drops {
            self.send(&ClientboundPacket::AddEntity {
                entity_id: drop.entity_id,
                uuid: drop.uuid,
                entity_type: survival::ITEM_ENTITY_TYPE,
                x: drop.x,
                y: drop.y,
                z: drop.z,
                data: 0,
            })?;
            self.send(&ClientboundPacket::SetItemEntity {
                entity_id: drop.entity_id,
                item: drop.stack,
            })?;
        }
        Ok(())
    }

    fn collect_drops(&mut self, x: f64, y: f64, z: f64) -> Result<(), SessionError> {
        let near = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drops_near(x, y, z);
        for drop in near {
            if !self.give_item(drop.stack)? {
                continue;
            }
            self.world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove_drop(drop.entity_id);
            self.broadcast_packet(&ClientboundPacket::TakeItem {
                item_id: drop.entity_id,
                player_id: self.entity_id,
                amount: drop.stack.count,
            })?;
            self.broadcast_packet(&ClientboundPacket::RemoveEntities {
                ids: vec![drop.entity_id],
            })?;
        }
        Ok(())
    }
}
