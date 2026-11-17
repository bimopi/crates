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
    fn broadcast_motion(
        &mut self,
        position: Option<(f64, f64, f64)>,
        rotation: Option<(f32, f32)>,
        on_ground: bool,
    ) -> Result<(), SessionError> {
        if !self.sent_ready {
            return Ok(());
        }
        let entity_id = self.entity_id;
        let mut yaw = self.sent_yaw;
        let mut pitch = self.sent_pitch;
        let mut yaw_changed = false;
        let mut rot_changed = false;
        if let Some((next_yaw, next_pitch)) = rotation {
            yaw_changed = entity::pack_degrees(next_yaw) != entity::pack_degrees(yaw);
            rot_changed =
                yaw_changed || entity::pack_degrees(next_pitch) != entity::pack_degrees(pitch);
            if rot_changed {
                yaw = next_yaw;
                pitch = next_pitch;
            }
        }
        let ground_changed = on_ground != self.sent_on_ground;

        if let Some((x, y, z)) = position {
            match entity::try_linear_delta((self.sent_x, self.sent_y, self.sent_z), (x, y, z)) {
                Some((0, 0, 0)) => {
                    if rot_changed || ground_changed {
                        self.send_look(entity_id, yaw, pitch, on_ground, yaw_changed)?;
                    }
                }
                Some(delta) => {
                    if rot_changed {
                        self.broadcast_except(&ClientboundPacket::MoveEntityPosRot {
                            entity_id,
                            delta,
                            yaw,
                            pitch,
                            on_ground,
                        })?;
                        if yaw_changed {
                            self.broadcast_except(&ClientboundPacket::RotateHead {
                                entity_id,
                                yaw,
                            })?;
                        }
                    } else {
                        self.broadcast_except(&ClientboundPacket::MoveEntityPos {
                            entity_id,
                            delta,
                            on_ground,
                        })?;
                    }
                    self.sent_x = x;
                    self.sent_y = y;
                    self.sent_z = z;
                    self.remember_look(yaw, pitch, on_ground, rot_changed);
                }
                None => {
                    self.broadcast_except(&ClientboundPacket::SyncEntityPosition {
                        entity_id,
                        x,
                        y,
                        z,
                        yaw,
                        pitch,
                        on_ground,
                    })?;
                    if yaw_changed {
                        self.broadcast_except(&ClientboundPacket::RotateHead { entity_id, yaw })?;
                    }
                    self.sent_x = x;
                    self.sent_y = y;
                    self.sent_z = z;
                    self.remember_look(yaw, pitch, on_ground, true);
                }
            }
        } else if rot_changed || ground_changed {
            self.send_look(entity_id, yaw, pitch, on_ground, yaw_changed)?;
        }
        Ok(())
    }

    fn send_look(
        &mut self,
        entity_id: i32,
        yaw: f32,
        pitch: f32,
        on_ground: bool,
        yaw_changed: bool,
    ) -> Result<(), SessionError> {
        self.broadcast_except(&ClientboundPacket::MoveEntityRot {
            entity_id,
            yaw,
            pitch,
            on_ground,
        })?;
        if yaw_changed {
            self.broadcast_except(&ClientboundPacket::RotateHead { entity_id, yaw })?;
        }
        self.remember_look(yaw, pitch, on_ground, true);
        Ok(())
    }

    fn remember_look(&mut self, yaw: f32, pitch: f32, on_ground: bool, rotation_sent: bool) {
        if rotation_sent {
            self.sent_yaw = yaw;
            self.sent_pitch = pitch;
        }
        self.sent_on_ground = on_ground;
    }

    fn teleport(&mut self, x: f64, y: f64, z: f64) -> Result<(), SessionError> {
        self.fall_distance = 0.0;
        self.ensure_chunks(x, z)?;
        self.send_position(x, y, z, self.sent_yaw, self.sent_pitch)?;
        self.entities.update_position(self.entity_id, x, y, z);
        self.sent_x = x;
        self.sent_y = y;
        self.sent_z = z;
        if self.sent_ready {
            self.broadcast_except(&ClientboundPacket::SyncEntityPosition {
                entity_id: self.entity_id,
                x,
                y,
                z,
                yaw: self.sent_yaw,
                pitch: self.sent_pitch,
                on_ground: self.sent_on_ground,
            })?;
        }
        self.message_local(&format!("Teletransportado a {x:.1} {y:.1} {z:.1}"))
    }

    fn feet(&self) -> Option<(f64, f64, f64)> {
        self.entities
            .get(self.entity_id)
            .map(|player| (player.x, player.y, player.z))
    }

    fn accept_position(&self, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
        // El borde es una pared para el cuerpo (vanilla lo mete en la colisión del
        // movimiento): no se cruza hacia fuera. Quien ya está fuera puede volver.
        let border = &self.rules.border;
        if border.contains_body(from.0, from.2) && !border.contains_body(to.0, to.2) {
            return false;
        }
        let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        if world.blocks_body(from.0, from.1, from.2) {
            return true;
        }
        world.passage_clear(from, to)
    }

    fn placement_blocked(&self, target: BlockCoord) -> bool {
        let Some((x, y, z)) = self.feet() else {
            return false;
        };
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .placement_hits_body(x, y, z, target)
    }

    fn correct_position(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
    ) -> Result<(), SessionError> {
        self.send_position(x, y, z, yaw, pitch)
    }

    /// Ángulos actuales del jugador según el registro de entidades.
    fn look_angles(&self) -> (f32, f32) {
        self.entities
            .get(self.entity_id)
            .map(|player| (player.yaw, player.pitch))
            .unwrap_or((self.sent_yaw, self.sent_pitch))
    }

    /// Manda una posición absoluta con su rotación y espera la confirmación del cliente.
    fn send_position(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
    ) -> Result<(), SessionError> {
        self.teleport_id += 1;
        let pending = PendingTeleport {
            id: self.teleport_id,
            x,
            y,
            z,
            yaw,
            pitch,
            sent_at: Instant::now(),
        };
        self.awaiting_teleport = Some(pending);
        self.send_pending(pending)
    }

    fn send_pending(&mut self, pending: PendingTeleport) -> Result<(), SessionError> {
        println!(
            "[teletransporte] {} id {} a {:.2} {:.2} {:.2}",
            self.player_name, pending.id, pending.x, pending.y, pending.z
        );
        self.send(&ClientboundPacket::PlayerPosition {
            teleport_id: pending.id,
            x: pending.x,
            y: pending.y,
            z: pending.z,
            yaw: pending.yaw,
            pitch: pending.pitch,
        })
    }

    /// Si el cliente no ha confirmado la corrección en un segundo, se reenvía.
    fn resend_pending_teleport(&mut self) -> Result<(), SessionError> {
        let Some(pending) = self.awaiting_teleport else {
            return Ok(());
        };
        if pending.sent_at.elapsed() < TELEPORT_RESEND_INTERVAL {
            return Ok(());
        }
        let pending = PendingTeleport {
            sent_at: Instant::now(),
            ..pending
        };
        self.awaiting_teleport = Some(pending);
        self.send_pending(pending)
    }

}
