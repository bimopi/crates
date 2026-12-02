#[test]
fn en_el_end_aparecen_endermen_y_no_zombis() {
    use crate::domain::dimensions::Dimension;

    let mut world = WorldState::default();
    world.set_dimension(Dimension::End);
    world.set_difficulty(2);
    let stone = crate::domain::block_state::default_state("end_stone");
    for x in -50..=50 {
        for z in -50..=50 {
            world.restore_block_state(BlockCoord::new(x, 40, z), stone);
        }
    }
    let player = MobTarget {
        entity_id: 1,
        x: 0.0,
        y: 41.0,
        z: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        vulnerable: true,
    };
    let mut next = 10;
    let mut enderman = false;
    let mut other = false;
    for _ in 0..400 {
        let events = world.step_creatures(&[player], || {
            next += 1;
            next
        });
        for mob in events.added {
            if mob.kind == MobKind::Enderman {
                enderman = true;
            } else {
                other = true;
            }
        }
        if enderman {
            break;
        }
    }
    assert!(enderman, "en el End no salió ningún enderman");
    assert!(!other, "en el End salió una criatura que no es un enderman");
}
