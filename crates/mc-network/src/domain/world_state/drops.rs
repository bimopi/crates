impl WorldState {
    pub fn spawn_drop(&mut self, drop: GroundDrop) {
        self.drops.push(drop);
    }

    /// El objeto ya se anunció a los clientes y puede caer y recogerse.
    pub fn reveal_drop(&mut self, entity_id: i32) {
        if let Some(drop) = self
            .drops
            .iter_mut()
            .find(|drop| drop.entity_id == entity_id)
        {
            drop.visible = true;
        }
    }

    pub fn drops(&self) -> Vec<GroundDrop> {
        self.drops
            .iter()
            .copied()
            .filter(|drop| drop.visible)
            .collect()
    }

    pub fn drops_near(&self, x: f64, y: f64, z: f64) -> Vec<GroundDrop> {
        self.drops
            .iter()
            .copied()
            .filter(|drop| drop.visible && drop.pickup_delay == 0)
            .filter(|drop| {
                let dx = drop.x - x;
                let dy = drop.y - (y + 0.5);
                let dz = drop.z - z;
                dx * dx + dy * dy + dz * dz <= PICKUP_DISTANCE_SQUARED
            })
            .collect()
    }

    pub fn remove_drop(&mut self, entity_id: i32) -> Option<GroundDrop> {
        let index = self
            .drops
            .iter()
            .position(|drop| drop.entity_id == entity_id)?;
        Some(self.drops.remove(index))
    }

    /// Avanza el mundo como mucho 20 ticks. La primera llamada solo arranca el reloj.
    pub fn step_drops(&mut self, now: Instant) -> DropEvents {
        let Some(last) = self.simulated_at else {
            self.simulated_at = Some(now);
            return DropEvents::default();
        };
        let elapsed = now.saturating_duration_since(last);
        let raw = u32::try_from(elapsed.as_millis() / 50).unwrap_or(MAX_CATCH_UP_TICKS);
        if raw == 0 {
            return DropEvents::default();
        }
        let ticks = raw.min(MAX_CATCH_UP_TICKS);
        self.simulated_at = if raw > MAX_CATCH_UP_TICKS {
            Some(now)
        } else {
            Some(last + Duration::from_millis(u64::from(ticks) * 50))
        };
        let mut events = DropEvents::default();
        for _ in 0..ticks {
            self.simulate_tick(&mut events);
        }
        let removed = events.removed.clone();
        events
            .relative
            .retain(|motion| !removed.contains(&motion.entity_id));
        events
            .absolute
            .retain(|motion| !removed.contains(&motion.entity_id));
        events
            .stacks
            .retain(|(entity_id, _)| !removed.contains(entity_id));
        events
    }

    fn simulate_tick(&mut self, events: &mut DropEvents) {
        let mut expired = Vec::new();
        for index in 0..self.drops.len() {
            if !self.drops[index].visible {
                continue;
            }
            let cell = BlockCoord::new(
                self.drops[index].x.floor() as i32,
                self.drops[index].y.floor() as i32,
                self.drops[index].z.floor() as i32,
            );
            // Fuera de la distancia de simulación no envejece ni se mueve.
            if !self.is_simulated(cell) {
                continue;
            }
            if self.drops[index].pickup_delay > 0 {
                self.drops[index].pickup_delay -= 1;
            }
            self.drops[index].age = self.drops[index].age.saturating_add(1);
            if self.drops[index].age >= DROP_LIFETIME_TICKS {
                expired.push(self.drops[index].entity_id);
                continue;
            }
            let drop = self.drops[index];
            let stepped = step_item(drop, |position| self.is_solid(position));
            let from = (drop.sent_x, drop.sent_y, drop.sent_z);
            let to = (stepped.x, stepped.y, stepped.z);
            self.drops[index].x = stepped.x;
            self.drops[index].y = stepped.y;
            self.drops[index].z = stepped.z;
            self.drops[index].vx = stepped.vx;
            self.drops[index].vy = stepped.vy;
            self.drops[index].vz = stepped.vz;
            self.drops[index].on_ground = stepped.on_ground;
            match linear_delta(from, to) {
                Some((0, 0, 0)) => {}
                Some(delta) => {
                    self.drops[index].sent_x = stepped.x;
                    self.drops[index].sent_y = stepped.y;
                    self.drops[index].sent_z = stepped.z;
                    events.relative.push(RelativeDrop {
                        entity_id: drop.entity_id,
                        delta,
                        on_ground: stepped.on_ground,
                    });
                }
                None => {
                    self.drops[index].sent_x = stepped.x;
                    self.drops[index].sent_y = stepped.y;
                    self.drops[index].sent_z = stepped.z;
                    events.absolute.push(AbsoluteDrop {
                        entity_id: drop.entity_id,
                        x: stepped.x,
                        y: stepped.y,
                        z: stepped.z,
                        on_ground: stepped.on_ground,
                    });
                }
            }
        }
        if !expired.is_empty() {
            self.drops.retain(|drop| !expired.contains(&drop.entity_id));
            events.removed.extend(expired);
        }
        self.merge_drops(events);
    }

    fn merge_drops(&mut self, events: &mut DropEvents) {
        let mut index = 0;
        while index < self.drops.len() {
            if !self.drops[index].visible || self.drops[index].stack.is_empty() {
                index += 1;
                continue;
            }
            let mut other = index + 1;
            while other < self.drops.len() {
                if !self.drops[other].visible
                    || !self.drops[index].stack.same_item_components(self.drops[other].stack)
                    || self.drops[other].stack.is_empty()
                {
                    other += 1;
                    continue;
                }
                let dx = self.drops[index].x - self.drops[other].x;
                let dy = self.drops[index].y - self.drops[other].y;
                let dz = self.drops[index].z - self.drops[other].z;
                if dx * dx + dy * dy + dz * dz > MERGE_DISTANCE_SQUARED {
                    other += 1;
                    continue;
                }
                // Cada objeto con su pila máxima: dos espadas en el suelo no se juntan.
                let room = MAX_STACK.min(self.drops[index].stack.max_stack_size())
                    - self.drops[index].stack.count;
                if room <= 0 {
                    other += 1;
                    continue;
                }
                let moved = room.min(self.drops[other].stack.count);
                self.drops[index].stack.count += moved;
                self.drops[other].stack.count -= moved;
                let survivor = (self.drops[index].entity_id, self.drops[index].stack);
                events.stacks.push(survivor);
                if self.drops[other].stack.count <= 0 {
                    events.removed.push(self.drops[other].entity_id);
                    self.drops.remove(other);
                } else {
                    events
                        .stacks
                        .push((self.drops[other].entity_id, self.drops[other].stack));
                    other += 1;
                }
            }
            index += 1;
        }
    }
}
