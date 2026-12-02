
fn lamp_changed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let lit = block_state::get_bool(state, "lit") == Some(true);
    let powered = has_neighbor_signal(level, position);
    if lit && !powered {
        if !level.is_scheduled(position) {
            level.schedule(position, LAMP_OFF_DELAY, priority::NORMAL);
        }
    } else if !lit && powered {
        level.set(position, block_state::with_bool(state, "lit", true));
    }
}

/// ¿Le llega señal al bloque que sostiene la antorcha? (`hasNeighborSignal` de la antorcha)
fn torch_signal<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> bool {
    if block_state::is(state, "redstone_wall_torch") {
        let Some(facing) = facing_of(state) else {
            return false;
        };
        let toward_wall = facing.opposite();
        has_signal(level, toward_wall.step(position), toward_wall)
    } else {
        has_signal(level, position.offset((0, -1, 0)), Facing::Down)
    }
}

/// `isToggledTooFrequently`: ocho cambios en tres segundos queman la antorcha.
fn toggled_too_frequently<L: BlockLevel + ?Sized>(
    level: &mut L,
    position: BlockCoord,
    add: bool,
) -> bool {
    let now = level.game_time();
    let sim = level.sim();
    if add {
        sim.torch_toggles.push((position, now));
    }
    sim.torch_toggles
        .iter()
        .filter(|(at, _)| *at == position)
        .count()
        >= TORCH_MAX_TOGGLES
}

fn torch_tick<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let signal = torch_signal(level, position, state);
    let now = level.game_time();
    level
        .sim()
        .torch_toggles
        .retain(|(_, when)| now - when <= TORCH_TOGGLE_WINDOW);
    if block_state::get_bool(state, "lit") == Some(true) {
        if signal {
            level.set(position, block_state::with_bool(state, "lit", false));
            if toggled_too_frequently(level, position, true) {
                level.schedule(position, TORCH_RESTART_DELAY, priority::NORMAL);
            }
        }
    } else if !signal && !toggled_too_frequently(level, position, false) {
        level.set(position, block_state::with_bool(state, "lit", true));
    }
}

/// Entrada trasera de un diodo (`DiodeBlock.getInputSignal`).
fn diode_input<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> u8 {
    let Some(facing) = facing_of(state) else {
        return 0;
    };
    let target = facing.step(position);
    let input = Signals::new(&View(level)).signal(target, facing);
    if input >= 15 {
        return input;
    }
    let target_state = level.state(target);
    let wire = if block_state::is(target_state, "redstone_wire") {
        block_state::get_int(target_state, "power").unwrap_or(0) as u8
    } else {
        0
    };
    input.max(wire)
}

/// Entrada lateral (`getAlternateSignal`): el repetidor solo mira diodos.
fn diode_side_input<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> u8 {
    let Some(facing) = facing_of(state) else {
        return 0;
    };
    let only_diodes = block_state::is(state, "repeater");
    let view = View(level);
    let signals = Signals::new(&view);
    let clockwise = facing.clockwise();
    let counter = facing.counter_clockwise();
    signals
        .control_input(clockwise.step(position), clockwise, only_diodes)
        .max(signals.control_input(counter.step(position), counter, only_diodes))
}

fn repeater_delay(state: i32) -> i32 {
    block_state::get_int(state, "delay").unwrap_or(1) * 2
}

/// `shouldPrioritize`: el diodo alimenta a otro diodo que no lo mira de frente.
fn diode_prioritized<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> bool {
    let Some(facing) = facing_of(state) else {
        return false;
    };
    let output = facing.opposite();
    let front = level.state(output.step(position));
    is_diode(front) && facing_of(front) != Some(output)
}

fn comparator_output<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> u8 {
    let input = diode_input(level, position, state);
    if input == 0 {
        return 0;
    }
    let side = diode_side_input(level, position, state);
    if side > input {
        0
    } else if block_state::get(state, "mode") == Some("subtract") {
        input - side
    } else {
        input
    }
}

fn diode_should_turn_on<L: BlockLevel + ?Sized>(
    level: &L,
    position: BlockCoord,
    state: i32,
) -> bool {
    let input = diode_input(level, position, state);
    if !block_state::is(state, "comparator") {
        return input > 0;
    }
    if input == 0 {
        return false;
    }
    let side = diode_side_input(level, position, state);
    input > side || (input == side && block_state::get(state, "mode") != Some("subtract"))
}

fn diode_changed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    if !is_sturdy_top(level.state(position.offset((0, -1, 0)))) {
        level.destroy(position, true);
        return;
    }
    let powered = block_state::get_bool(state, "powered") == Some(true);
    if block_state::is(state, "comparator") {
        if level.is_scheduled(position) {
            return;
        }
        let output = comparator_output(level, position, state);
        let stored = level
            .sim_ref()
            .comparator_outputs
            .get(&position)
            .copied()
            .unwrap_or(0);
        if output != stored || powered != diode_should_turn_on(level, position, state) {
            let urgency = if diode_prioritized(level, position, state) {
                priority::HIGH
            } else {
                priority::NORMAL
            };
            level.schedule(position, COMPARATOR_DELAY, urgency);
        }
        return;
    }
    // Repetidor: el bloqueo cambia con la entrada lateral (`updateShape`).
    let locked = diode_side_input(level, position, state) > 0;
    let mut state = state;
    if block_state::get_bool(state, "locked") != Some(locked) {
        state = block_state::with_bool(state, "locked", locked);
        level.set(position, state);
    }
    if locked {
        return;
    }
    let should = diode_should_turn_on(level, position, state);
    if powered != should && !level.is_scheduled(position) {
        let urgency = if diode_prioritized(level, position, state) {
            priority::EXTREMELY_HIGH
        } else if powered {
            priority::VERY_HIGH
        } else {
            priority::HIGH
        };
        level.schedule(position, repeater_delay(state), urgency);
    }
}

fn repeater_tick<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    if block_state::get_bool(state, "locked") == Some(true) {
        return;
    }
    let powered = block_state::get_bool(state, "powered") == Some(true);
    let should = diode_should_turn_on(level, position, state);
    if powered && !should {
        level.set(position, block_state::with_bool(state, "powered", false));
    } else if !powered {
        level.set(position, block_state::with_bool(state, "powered", true));
        if !should {
            // El pulso dura al menos el retardo, como vanilla.
            level.schedule(position, repeater_delay(state), priority::VERY_HIGH);
        }
    }
}

/// `refreshOutputState` del comparador.
fn comparator_refresh<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let output = comparator_output(level, position, state);
    let old = level
        .sim()
        .comparator_outputs
        .insert(position, output)
        .unwrap_or(0);
    let compare = block_state::get(state, "mode") != Some("subtract");
    if old != output || compare {
        let should = diode_should_turn_on(level, position, state);
        let powered = block_state::get_bool(state, "powered") == Some(true);
        if powered != should {
            level.set(position, block_state::with_bool(state, "powered", should));
        }
        // La salida puede cambiar sin cambiar el estado: se avisa al bloque de delante.
        level.notify(position);
    }
}

/// Puerta: cualquiera de las dos mitades alimentada la abre (`DoorBlock.neighborChanged`).
fn door_changed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let other = if block_state::get(state, "half") == Some("lower") {
        position.offset((0, 1, 0))
    } else {
        position.offset((0, -1, 0))
    };
    let signal = has_neighbor_signal(level, position) || has_neighbor_signal(level, other);
    if block_state::get_bool(state, "powered") == Some(signal) {
        return;
    }
    let apply = |door: i32| {
        block_state::with_bool(
            block_state::with_bool(door, "powered", signal),
            "open",
            signal,
        )
    };
    let other_state = level.state(other);
    level.set(position, apply(state));
    if block_state::same_block(other_state, state) {
        level.set(other, apply(other_state));
    }
}

/// Palanca o botón: se cae si desaparece el bloque al que está pegado.
fn attached_support<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let Some(attached) = attached_direction(state) else {
        return;
    };
    let support = attached.opposite().step(position);
    if !sturdy(level.state(support)) {
        level.destroy(position, true);
    }
}
