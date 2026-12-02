
#[cfg(test)]
mod tests {
    use super::super::super::block_update;
    use super::super::super::level::test_level::TestLevel;
    use super::*;

    fn at(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new(x, y, z)
    }

    fn lever(level: &mut TestLevel, position: BlockCoord, powered: bool) {
        let state = block_state::with(block_state::default_state("lever"), "face", "floor");
        level.set(position, block_state::with_bool(state, "powered", powered));
    }

    fn run(level: &mut TestLevel, ticks: u32) {
        for _ in 0..ticks {
            block_update::run_tick(level);
        }
    }

    fn lit(level: &TestLevel, position: BlockCoord) -> bool {
        block_state::get_bool(level.state(position), "lit") == Some(true)
    }

    fn powered(level: &TestLevel, position: BlockCoord) -> bool {
        block_state::get_bool(level.state(position), "powered") == Some(true)
    }

    #[test]
    fn a_lamp_lights_at_once_and_turns_off_four_ticks_later() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let lamp = at(0, 1, 0);
        level.named(lamp, "redstone_lamp");
        lever(&mut level, at(1, 1, 0), true);
        run(&mut level, 1);
        assert!(lit(&level, lamp));
        lever(&mut level, at(1, 1, 0), false);
        run(&mut level, 4);
        assert!(lit(&level, lamp), "sigue encendida durante el retardo");
        run(&mut level, 1);
        assert!(!lit(&level, lamp));
    }

    #[test]
    fn a_torch_on_a_powered_block_turns_off_and_burns_out_when_clocked() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let support = at(0, 1, 0);
        let torch = at(0, 2, 0);
        level.named(support, "stone");
        level.set(torch, block_state::default_state("redstone_torch"));
        lever(&mut level, at(1, 1, 0), false);
        run(&mut level, 3);
        assert!(lit(&level, torch));
        // Palanca pegada a la piedra: la alimenta fuerte y la antorcha se apaga a los 2 tics.
        let wall_lever = block_state::with_bool(
            block_state::with(
                block_state::with(block_state::default_state("lever"), "face", "wall"),
                "facing",
                "east",
            ),
            "powered",
            true,
        );
        level.set(at(1, 1, 0), wall_lever);
        run(&mut level, 1);
        assert!(lit(&level, torch));
        run(&mut level, 2);
        assert!(!lit(&level, torch));
        // Ocho apagados en menos de 60 tics la queman: deja de encenderse.
        let mut toggles = 1;
        for _ in 0..20 {
            let state = level.state(at(1, 1, 0));
            let flipped = block_state::with_bool(state, "powered", !powered(&level, at(1, 1, 0)));
            level.set(at(1, 1, 0), flipped);
            run(&mut level, 3);
            if !powered(&level, at(1, 1, 0)) && lit(&level, torch) {
                toggles += 1;
            }
        }
        assert!(toggles < 10, "se quema antes de diez ciclos: {toggles}");
        // Apagada la palanca, a los 160 tics vuelve a encenderse.
        level.set(
            at(1, 1, 0),
            block_state::with_bool(wall_lever, "powered", false),
        );
        run(&mut level, 200);
        assert!(lit(&level, torch));
    }

    fn repeater(facing: &str, delay: i32) -> i32 {
        block_state::with_int(
            block_state::with(block_state::default_state("repeater"), "facing", facing),
            "delay",
            delay,
        )
    }

    #[test]
    fn a_repeater_waits_its_delay_and_a_side_repeater_locks_it() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        // Entrada al oeste (x=-1), salida al este: `facing` apunta a la entrada.
        let diode = at(0, 1, 0);
        level.set(diode, repeater("west", 2));
        let lamp = at(1, 1, 0);
        level.named(lamp, "redstone_lamp");
        lever(&mut level, at(-1, 1, 0), true);
        run(&mut level, 4);
        assert!(!powered(&level, diode), "retardo de 2 = 4 tics");
        run(&mut level, 1);
        assert!(powered(&level, diode));
        run(&mut level, 1);
        assert!(lit(&level, lamp));

        // Un repetidor encendido que entra por el lado lo bloquea.
        let side = at(0, 1, 1);
        level.named(at(0, 1, 2), "redstone_block");
        level.set(side, repeater("south", 1));
        run(&mut level, 2);
        run(&mut level, 1);
        assert_eq!(
            block_state::get_bool(level.state(diode), "locked"),
            Some(true)
        );
        lever(&mut level, at(-1, 1, 0), false);
        run(&mut level, 10);
        assert!(powered(&level, diode), "bloqueado conserva la salida");
    }

    fn comparator(mode: &str) -> i32 {
        block_state::with(
            block_state::with(block_state::default_state("comparator"), "facing", "west"),
            "mode",
            mode,
        )
    }

    /// Línea de polvo desde `from` hacia `dir`, con un bloque de redstone al final: el
    /// polvo de `from` queda con potencia `power`.
    fn dust_line(level: &mut TestLevel, from: BlockCoord, dir: Facing, power: i32) {
        let length = 16 - power;
        for step in 0..length {
            level.set(
                dir.step_by(from, step),
                block_state::default_state("redstone_wire"),
            );
        }
        level.set(
            dir.step_by(from, length),
            block_state::default_state("redstone_block"),
        );
    }

    #[test]
    fn a_comparator_compares_and_subtracts() {
        for (mode, side_power, expected) in [
            ("compare", 10, 15u8),
            ("compare", 15, 15),
            ("subtract", 6, 9),
        ] {
            let mut level = TestLevel {
                floor: 1,
                ..TestLevel::default()
            };
            let diode = at(0, 1, 0);
            level.set(diode, comparator(mode));
            level.named(at(-1, 1, 0), "redstone_block");
            dust_line(&mut level, at(0, 1, 1), Facing::South, side_power);
            run(&mut level, 4);
            let wire = block_state::get_int(level.state(at(0, 1, 1)), "power");
            assert_eq!(wire, Some(side_power));
            let output = level.sim.comparator_outputs.get(&diode).copied();
            assert_eq!(output, Some(expected), "{mode} con lado {side_power}");
            assert!(powered(&level, diode));
            // La señal sale por delante (al este) con esa fuerza.
            let view = View(&level);
            let signals = Signals::new(&view);
            assert_eq!(signals.signal(diode, Facing::West), expected);
        }
        // Comparar con el lado más fuerte que la entrada: apagado.
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let diode = at(0, 1, 0);
        level.set(diode, comparator("compare"));
        dust_line(&mut level, at(-1, 1, 0), Facing::West, 5);
        dust_line(&mut level, at(0, 1, 1), Facing::South, 9);
        run(&mut level, 4);
        assert!(!powered(&level, diode));
        assert_eq!(
            level
                .sim
                .comparator_outputs
                .get(&diode)
                .copied()
                .unwrap_or(0),
            0
        );
    }

    #[test]
    fn buttons_stay_pressed_twenty_or_thirty_ticks() {
        for (name, ticks) in [("stone_button", 20u32), ("oak_button", 30)] {
            let mut level = TestLevel::default();
            let support = at(0, 1, 0);
            level.named(support, "stone");
            let button = block_state::with(block_state::default_state(name), "face", "floor");
            let position = at(0, 2, 0);
            level.put(position, button);
            let pressed = use_block(button).flatten().expect("se pulsa");
            level.set(position, pressed);
            run(&mut level, ticks - 1);
            assert!(powered(&level, position), "{name}");
            assert!(
                use_block(level.state(position)) == Some(None),
                "pulsado no se repite"
            );
            run(&mut level, 2);
            assert!(!powered(&level, position), "{name}");
        }
    }

    #[test]
    fn a_pressure_plate_follows_what_stands_on_it() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let plate = at(0, 1, 0);
        level.named(plate, "stone_pressure_plate");
        let lamp = at(0, -1, 0);
        level.put(lamp, block_state::default_state("redstone_lamp"));
        // Un objeto no pulsa la de piedra; un jugador sí.
        level.entities.insert(plate, (1, 0));
        entity_inside(&mut level, plate);
        assert!(!powered(&level, plate));
        level.entities.insert(plate, (1, 1));
        entity_inside(&mut level, plate);
        assert!(powered(&level, plate));
        run(&mut level, 2);
        assert!(
            lit(&level, lamp),
            "la placa alimenta fuerte el bloque de debajo"
        );
        level.entities.clear();
        run(&mut level, 25);
        assert!(!powered(&level, plate));

        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let weighted = at(0, 1, 0);
        level.named(weighted, "light_weighted_pressure_plate");
        level.entities.insert(weighted, (4, 0));
        entity_inside(&mut level, weighted);
        assert_eq!(
            block_state::get_int(level.state(weighted), "power"),
            Some(4)
        );
    }

    #[test]
    fn iron_doors_and_trapdoors_open_with_power() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let lower = at(0, 1, 0);
        let door = block_state::default_state("iron_door");
        let lower_state = block_state::with(door, "half", "lower");
        let upper_state = block_state::with(door, "half", "upper");
        level.put(lower, lower_state);
        level.put(at(0, 2, 0), upper_state);
        let trapdoor = at(3, 1, 0);
        level.named(trapdoor, "iron_trapdoor");
        level.named(at(1, 2, 0), "redstone_block");
        level.sim.note_change(at(1, 2, 0));
        level.named(at(4, 1, 0), "redstone_block");
        level.sim.note_change(at(4, 1, 0));
        run(&mut level, 1);
        assert_eq!(
            block_state::get_bool(level.state(lower), "open"),
            Some(true)
        );
        assert_eq!(
            block_state::get_bool(level.state(at(0, 2, 0)), "open"),
            Some(true)
        );
        assert_eq!(
            block_state::get_bool(level.state(trapdoor), "open"),
            Some(true)
        );
        // A mano no se abre la trampilla de hierro; la de roble sí.
        assert_eq!(use_block(level.state(trapdoor)), Some(None));
        let oak = block_state::default_state("oak_trapdoor");
        let opened = use_block(oak).flatten().expect("se abre");
        assert_eq!(block_state::get_bool(opened, "open"), Some(true));
        level.set(at(1, 2, 0), 0);
        run(&mut level, 1);
        assert_eq!(
            block_state::get_bool(level.state(lower), "open"),
            Some(false)
        );
    }

    #[test]
    fn an_observer_pulses_when_the_watched_block_changes() {
        let mut level = TestLevel::default();
        let observer = at(0, 1, 0);
        // Mira al este (x=1) y emite al oeste (x=-1).
        level.put(
            observer,
            block_state::with(block_state::default_state("observer"), "facing", "east"),
        );
        let lamp = at(-1, 1, 0);
        level.named(lamp, "redstone_lamp");
        run(&mut level, 2);
        level.named(at(1, 1, 0), "stone");
        level.sim.note_change(at(1, 1, 0));
        run(&mut level, 3);
        assert!(powered(&level, observer));
        assert!(lit(&level, lamp));
        run(&mut level, 2);
        assert!(!powered(&level, observer));
    }

    #[test]
    fn a_powered_dispenser_fires_once_per_pulse() {
        let mut level = TestLevel::default();
        let dropper = at(0, 1, 0);
        level.named(dropper, "dropper");
        level.set(at(1, 1, 0), block_state::default_state("redstone_block"));
        run(&mut level, 1);
        assert_eq!(
            block_state::get_bool(level.state(dropper), "triggered"),
            Some(true)
        );
        assert!(level.sim.dispensed.is_empty(), "dispara a los 4 tics");
        run(&mut level, 5);
        assert_eq!(level.sim.dispensed, vec![dropper]);
        run(&mut level, 10);
        assert_eq!(level.sim.dispensed.len(), 1, "un pulso, un disparo");
    }

    #[test]
    fn powered_tnt_is_primed() {
        let mut level = TestLevel::default();
        let tnt = at(0, 1, 0);
        level.named(tnt, "tnt");
        level.set(at(1, 1, 0), block_state::default_state("redstone_block"));
        run(&mut level, 1);
        assert_eq!(level.state(tnt), 0);
        assert_eq!(level.sim.primed, vec![(tnt, tnt::PRIMED_FUSE_TICKS)]);
    }
}
