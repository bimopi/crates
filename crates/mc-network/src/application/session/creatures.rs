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
    /// Usa un huevo sobre la cara pulsada: aparece una criatura persistente en la casilla
    /// libre que hay tras esa cara. Sin límite de spawn natural, para probar cuántas caben.
    fn use_spawn_egg(
        &mut self,
        kind: MobKind,
        position: BlockCoord,
        offset: (i32, i32, i32),
    ) -> Result<(), SessionError> {
        if kind.is_monster() && self.difficulty() == 0 {
            return self.message_local("Los monstruos no aparecen en Pacífico. Usa /difficulty normal para habilitarlos.");
        }
        // Como vanilla, el huevo aparece aunque el cuerpo del jugador ocupe la casilla
        // (al pulsar el suelo bajo sus pies): solo hace falta que sea aire.
        let target = position.offset(offset);
        if self.block_state(target) != BLOCK_STATE_AIR {
            return self.resend_block(target);
        }
        let entity_id = self.entities.allocate_entity_id();
        let mob = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .summon_mob(kind, target, entity_id);
        self.broadcast_packet(&mobs::add_packet(&mob))?;
        self.broadcast_packet(&mobs::sync_packet(&mob))?;
        if let Some(data) = mobs::data_packet(&mob) {
            self.broadcast_packet(&data)?;
        }
        if !self.creative {
            self.consume_held()?;
        }
        Ok(())
    }

    /// Anuncia a quien entra las criaturas que ya andan por el mundo.
    fn send_existing_mobs(&mut self) -> Result<(), SessionError> {
        let mobs = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mobs();
        for mob in mobs {
            if !mob.is_alive() {
                continue;
            }
            self.send(&mobs::add_packet(&mob))?;
            self.send(&mobs::sync_packet(&mob))?;
            if let Some(data) = mobs::data_packet(&mob) {
                self.send(&data)?;
            }
        }
        let frames: Vec<_> = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.item_frames().to_vec()
        };
        for frame in &frames {
            for pkt in item_frame_packets(frame) {
                self.send(&pkt)?;
            }
        }
        let (bodies, bar, data) = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            (world.end_bodies(), world.end_boss_bar(), world.end_living_data())
        };
        for body in bodies {
            self.send(&crate::domain::dimensions::end_fight::spawn_packet(&body))?;
        }
        for item in &data {
            self.send(&crate::domain::dimensions::end_fight::datum_packet(item))?;
        }
        if let Some((entity_id, progress)) = bar {
            self.send(&crate::domain::dimensions::end_fight::boss_packet(
                crate::domain::dimensions::end_fight::EndBoss::Add { entity_id, progress },
            ))?;
        }
        self.send_combat_world()
    }
}
