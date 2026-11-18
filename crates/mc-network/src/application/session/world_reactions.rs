// Lo que el jugador hace con los bloques de la fase 2: pulsar componentes de
// redstone (botones, repetidores, comparadores, trampillas), prender fuego con un
// mechero o una carga ígnea, y quemarse dentro del fuego. La simulación de los
// bloques corre en el tic del mundo (`block_tick`).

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
    /// Pulsa un componente de redstone. Devuelve `false` si el bloque no lo es.
    fn use_component(&mut self, position: BlockCoord, clicked_state: i32) -> Result<bool, SessionError> {
        let Some(used) = redstone::components::use_block(clicked_state) else {
            return Ok(false);
        };
        match used {
            Some(state) => {
                self.change_block(position, state)?;
            }
            None => self.resend_block(position)?,
        }
        Ok(true)
    }

    /// Mechero o carga ígnea sobre un bloque: el TNT se enciende y una casilla libre
    /// que lo aguante se prende (`FlintAndSteelItem.useOn`). Devuelve `false` si el
    /// objeto de la mano no prende fuego.
    fn use_igniter(&mut self, position: BlockCoord, offset: (i32, i32, i32)) -> Result<bool, SessionError> {
        let held = self.inventory.held();
        if held.is_empty()
            || (held.item_id != placement_rules::FLINT_AND_STEEL && held.item_id != placement_rules::FIRE_CHARGE)
        {
            return Ok(false);
        }
        let charge = held.item_id == placement_rules::FIRE_CHARGE;
        if tnt::is_tnt(self.block_state(position)) {
            self.ignite(position, tnt::PRIMED_FUSE_TICKS)?;
        } else {
            let target = position.offset(offset);
            let fire = {
                let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
                fire::placement(&|cell| world.block_state(cell), target)
            };
            let Some(fire) = fire else {
                self.resend_block(target)?;
                return Ok(true);
            };
            self.change_block(target, fire)?;
        }
        if charge && !self.creative {
            self.consume_held()?;
        }
        Ok(true)
    }

    /// Daño del fuego que toca el cuerpo, con la pausa de invulnerabilidad.
    fn burn_in_fire(&mut self, ticks: i32) -> Result<(), SessionError> {
        if self.dead || self.creative {
            return Ok(());
        }
        let Some((x, y, z)) = self.feet() else {
            return Ok(());
        };
        let (wet, damage) = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            (world.body_in_water(x, y, z), world.body_in_fire(x, y, z))
        };
        if wet {
            self.breath.fire_ticks = 0;
            return Ok(());
        }
        let Some(damage) = damage
        else {
            return Ok(());
        };
        for _ in 0..ticks {
            if let Some(amount) = fire::step_in_fire(&mut self.breath, damage) {
                self.apply_damage(amount, format!("{} ardió en llamas", self.player_name))?;
                if self.dead {
                    break;
                }
            }
        }
        Ok(())
    }
}
