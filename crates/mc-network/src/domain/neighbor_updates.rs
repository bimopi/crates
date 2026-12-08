//! Reglas de soporte y estados acoplados para los bloques de 26.3.

use super::flat_world::BLOCK_STATE_AIR;
use super::fluid;
use super::foliage;
use super::survival;
use super::BlockCoord;

const FARMLAND_FIRST: i32 = 6875;
const FARMLAND_LAST: i32 = 6882;
const CHORUS_PLANT_FIRST: i32 = 16617;
const CHORUS_PLANT_LAST: i32 = 16680;
const CHORUS_FLOWER_FIRST: i32 = 16681;
const CHORUS_FLOWER_LAST: i32 = 16686;

fn is_chorus_plant(state: i32) -> bool {
    (CHORUS_PLANT_FIRST..=CHORUS_PLANT_LAST).contains(&state)
}

fn is_chorus_flower(state: i32) -> bool {
    (CHORUS_FLOWER_FIRST..=CHORUS_FLOWER_LAST).contains(&state)
}

fn supports_chorus(state: i32) -> bool {
    is_chorus_plant(state) || super::block_state::is(state, "end_stone")
}

const DOORS: &[DoorFamily] = &[
    DoorFamily {
        first_state: 7243,
        default_state: 7254,
        item_id: 889,
        iron: false,
    }, // oak
    DoorFamily {
        first_state: 8465,
        default_state: 8476,
        item_id: 888,
        iron: true,
    }, // iron
    DoorFamily {
        first_state: 15971,
        default_state: 15982,
        item_id: 890,
        iron: false,
    }, // spruce
    DoorFamily {
        first_state: 16035,
        default_state: 16046,
        item_id: 891,
        iron: false,
    }, // birch
    DoorFamily {
        first_state: 16099,
        default_state: 16110,
        item_id: 892,
        iron: false,
    }, // jungle
    DoorFamily {
        first_state: 16163,
        default_state: 16174,
        item_id: 893,
        iron: false,
    }, // acacia
    DoorFamily {
        first_state: 16227,
        default_state: 16238,
        item_id: 894,
        iron: false,
    }, // cherry
    DoorFamily {
        first_state: 16291,
        default_state: 16302,
        item_id: 895,
        iron: false,
    }, // dark oak
    DoorFamily {
        first_state: 16355,
        default_state: 16366,
        item_id: 896,
        iron: false,
    }, // pale oak
    DoorFamily {
        first_state: 16419,
        default_state: 16430,
        item_id: 897,
        iron: false,
    }, // mangrove
    DoorFamily {
        first_state: 16483,
        default_state: 16494,
        item_id: 898,
        iron: false,
    }, // poplar
    DoorFamily {
        first_state: 16547,
        default_state: 16558,
        item_id: 899,
        iron: false,
    }, // bamboo
    DoorFamily {
        first_state: 24871,
        default_state: 24882,
        item_id: 900,
        iron: false,
    }, // crimson
    DoorFamily {
        first_state: 24935,
        default_state: 24946,
        item_id: 901,
        iron: false,
    }, // warped
    DoorFamily {
        first_state: 31853,
        default_state: 31864,
        item_id: 902,
        iron: false,
    }, // copper
    DoorFamily {
        first_state: 31917,
        default_state: 31928,
        item_id: 903,
        iron: false,
    }, // exposed copper
    DoorFamily {
        first_state: 31981,
        default_state: 31992,
        item_id: 904,
        iron: false,
    }, // weathered copper
    DoorFamily {
        first_state: 32045,
        default_state: 32056,
        item_id: 905,
        iron: false,
    }, // oxidized copper
    DoorFamily {
        first_state: 32109,
        default_state: 32120,
        item_id: 906,
        iron: false,
    }, // waxed copper
    DoorFamily {
        first_state: 32173,
        default_state: 32184,
        item_id: 907,
        iron: false,
    }, // waxed exposed copper
    DoorFamily {
        first_state: 32237,
        default_state: 32248,
        item_id: 908,
        iron: false,
    }, // waxed weathered copper
    DoorFamily {
        first_state: 32301,
        default_state: 32312,
        item_id: 909,
        iron: false,
    }, // waxed oxidized copper
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoorToggle {
    pub clicked_state: i32,
    pub partner_state: i32,
    pub clicked_upper: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NeighborBlockUpdate {
    pub position: BlockCoord,
    pub old_state: i32,
    pub drop_item: Option<i32>,
}

#[derive(Debug, Clone, Copy)]
struct DoorFamily {
    first_state: i32,
    default_state: i32,
    item_id: i32,
    iron: bool,
}

#[derive(Debug, Clone, Copy)]
struct TorchSupport {
    support: BlockCoord,
    item_id: i32,
}

/// Devuelve el par de estados que se deben cambiar al abrir o cerrar una puerta.
/// El estado está codificado con `open` en el bit 1 y `half` en el bit 3.
pub fn toggle_door(state: i32) -> Option<DoorToggle> {
    let family = door_family(state)?;
    if family.iron {
        return None;
    }
    let clicked_upper = (state - family.first_state) & 8 == 0;
    Some(DoorToggle {
        clicked_state: family.first_state + ((state - family.first_state) ^ 2),
        partner_state: family.first_state + ((state - family.first_state) ^ 10),
        clicked_upper,
    })
}

pub fn door_partner_state(state: i32) -> Option<i32> {
    let family = door_family(state)?;
    Some(family.first_state + ((state - family.first_state) ^ 8))
}

pub fn door_default_state(state: i32) -> Option<i32> {
    door_family(state).map(|family| family.default_state)
}

/// Solo la mitad inferior produce el objeto, incluso si se mina la superior.
pub fn door_drop_item(state: i32) -> Option<i32> {
    let family = door_family(state)?;
    let lower = (state - family.first_state) & 8 != 0;
    lower.then_some(family.item_id)
}

/// Construye los estados inferior y superior de la puerta que lleva el jugador.
pub fn door_placement(item_id: i32, yaw: f32) -> Option<(i32, i32)> {
    let family = DOORS.iter().find(|door| door.item_id == item_id)?;
    let default_offset = family.default_state - family.first_state;
    let facing = match ((yaw / 90.0 + 0.5).floor() as i32) & 3 {
        0 => 1, // sur
        1 => 2, // oeste
        2 => 0, // norte
        _ => 3, // este
    };
    let lower = family.first_state + facing * 16 + ((default_offset & 7) | 8);
    let upper = family.first_state + ((lower - family.first_state) ^ 8);
    Some((lower, upper))
}

pub fn is_door_state(state: i32) -> bool {
    door_family(state).is_some()
}

/// Regla de soporte: devuelve el objeto que cae cuando el bloque queda inválido.
/// El soporte se consulta contra el estado actual del mundo.
pub fn drop_item_if_unsupported(
    position: BlockCoord,
    state: i32,
    block_at: impl Fn(BlockCoord) -> i32,
) -> Option<Option<i32>> {
    if let Some(torch) = torch_support(position, state) {
        return (!supports_torch(block_at(torch.support))).then_some(Some(torch.item_id));
    }

    if foliage::needs_neighbor_support(state) {
        if !foliage::has_support(state, block_at(position.offset((0, -1, 0)))) {
            let drop_item = if foliage::is_double_upper(state) {
                None
            } else {
                survival::dropped_item(state, None)
            };
            return Some(drop_item);
        }
        return None;
    }

    if let Some((item_id, pitcher_half)) = crop_info(state) {
        if let Some(upper) = pitcher_half {
            if upper {
                return (block_at(position.offset((0, -1, 0))) != state + 1).then_some(None);
            }
            let has_farmland = is_farmland(block_at(position.offset((0, -1, 0))));
            let has_upper = block_at(position.offset((0, 1, 0))) == state - 1;
            return (!has_farmland || !has_upper).then_some(Some(item_id));
        }
        let below = block_at(position.offset((0, -1, 0)));
        return (!is_farmland(below)).then_some(Some(item_id));
    }

    if is_chorus_plant(state) {
        let below = block_at(position.offset((0, -1, 0)));
        let above = block_at(position.offset((0, 1, 0)));
        let vertical = above != BLOCK_STATE_AIR && below != BLOCK_STATE_AIR;
        let mut survived = supports_chorus(below);
        for (dx, dz) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
            let side = position.offset((dx, 0, dz));
            if is_chorus_plant(block_at(side)) {
                if vertical {
                    survived = false;
                    break;
                }
                if supports_chorus(block_at(side.offset((0, -1, 0)))) {
                    survived = true;
                }
            }
        }
        if !survived {
            let hash = position.x.wrapping_mul(73856093)
                ^ position.y.wrapping_mul(19349663)
                ^ position.z.wrapping_mul(83492791);
            let drop = if (hash & 1) == 0 {
                mc_registry::domain::item_registry::item_id("chorus_fruit")
            } else {
                None
            };
            return Some(drop);
        }
        return None;
    }

    if is_chorus_flower(state) {
        let below = block_at(position.offset((0, -1, 0)));
        if supports_chorus(below) {
            return None;
        }
        if below != BLOCK_STATE_AIR {
            return Some(mc_registry::domain::item_registry::item_id("chorus_flower"));
        }
        let mut sides = 0;
        let mut valid = true;
        for (dx, dz) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
            let neighbor = block_at(position.offset((dx, 0, dz)));
            if is_chorus_plant(neighbor) {
                sides += 1;
            } else if neighbor != BLOCK_STATE_AIR {
                valid = false;
                break;
            }
        }
        return (!(valid && sides == 1))
            .then_some(mc_registry::domain::item_registry::item_id("chorus_flower"));
    }

    let family = door_family(state)?;
    let upper = (state - family.first_state) & 8 == 0;
    let partner = family.first_state + ((state - family.first_state) ^ 8);
    if upper {
        let lower = block_at(position.offset((0, -1, 0)));
        (lower != partner).then_some(None)
    } else {
        let below = block_at(position.offset((0, -1, 0)));
        let upper_state = block_at(position.offset((0, 1, 0)));
        (!supports_torch(below) || upper_state != partner).then_some(Some(family.item_id))
    }
}

fn door_family(state: i32) -> Option<&'static DoorFamily> {
    DOORS
        .iter()
        .find(|family| (family.first_state..family.first_state + 64).contains(&state))
}

fn is_farmland(state: i32) -> bool {
    (FARMLAND_FIRST..=FARMLAND_LAST).contains(&state)
}

fn supports_torch(state: i32) -> bool {
    state != BLOCK_STATE_AIR
        && !fluid::is_fluid(state)
        && !foliage::passes_through(state)
        && torch_support(BlockCoord::new(0, 0, 0), state).is_none()
        && crop_info(state).is_none()
        && !is_door_state(state)
}

/// Regla compartida para la base de una puerta y bloques que necesitan una cara sólida.
pub fn supports_door(state: i32) -> bool {
    supports_torch(state)
}

pub fn needs_neighbor_support(state: i32) -> bool {
    torch_support(BlockCoord::new(0, 0, 0), state).is_some()
        || crop_info(state).is_some()
        || is_door_state(state)
        || is_chorus_plant(state)
        || is_chorus_flower(state)
        || foliage::needs_neighbor_support(state)
}

fn torch_support(position: BlockCoord, state: i32) -> Option<TorchSupport> {
    let (support_offset, item_id) = match state {
        4926 => ((0, -1, 0), 395),                        // torch
        4927..=4930 => (wall_support(state - 4927), 395), // wall torch
        8555..=8556 => ((0, -1, 0), 825),                 // redstone torch
        8557..=8564 => (wall_support((state - 8557) / 2), 825),
        8676 => ((0, -1, 0), 439), // soul torch
        8677..=8680 => (wall_support(state - 8677), 439),
        8681 => ((0, -1, 0), 440), // copper torch
        8682..=8685 => (wall_support(state - 8682), 440),
        _ => return None,
    };
    Some(TorchSupport {
        support: position.offset(support_offset),
        item_id,
    })
}

/// Facing norte, sur, oeste y este: el soporte queda detrás de la antorcha.
fn wall_support(facing: i32) -> (i32, i32, i32) {
    match facing {
        0 => (0, 0, 1),
        1 => (0, 0, -1),
        2 => (1, 0, 0),
        _ => (-1, 0, 0),
    }
}

fn crop_info(state: i32) -> Option<(i32, Option<bool>)> {
    let item_id = match state {
        6867..=6874 => 1065,                   // wheat seeds
        12402..=12409 => 1378,                 // carrot
        12410..=12417 => 1379,                 // potato
        16792..=16795 => 1439,                 // beetroot seeds
        10076..=10083 | 10068..=10071 => 1258, // pumpkin seeds and attached stem
        10084..=10091 | 10072..=10075 => 1259, // melon seeds and attached stem
        16778..=16779 => 1436,                 // torchflower seeds
        16780..=16789 => 1437,                 // pitcher pod
        _ => return None,
    };
    let pitcher_half = match state {
        16780..=16789 => Some(state % 2 == 0),
        _ => None,
    };
    Some((item_id, pitcher_half))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_and_wall_torches_drop_the_matching_item_when_support_is_removed() {
        let torch = BlockCoord::new(3, 64, 3);
        assert_eq!(
            drop_item_if_unsupported(torch, 4926, |position| {
                if position == torch.offset((0, -1, 0)) {
                    1
                } else {
                    0
                }
            }),
            None
        );
        assert_eq!(
            drop_item_if_unsupported(torch, 4926, |_| BLOCK_STATE_AIR),
            Some(Some(395))
        );

        let wall_torch = torch.offset((1, 0, 0)); // facing north; support is to the south
        assert_eq!(
            drop_item_if_unsupported(wall_torch, 4927, |position| {
                if position == wall_torch.offset((0, 0, 1)) {
                    1
                } else {
                    0
                }
            }),
            None
        );
        assert_eq!(
            drop_item_if_unsupported(wall_torch, 4927, |_| BLOCK_STATE_AIR),
            Some(Some(395))
        );
        assert_eq!(torch_support(torch, 8558).unwrap().item_id, 825);
        assert_eq!(torch_support(torch, 8678).unwrap().item_id, 439);
        assert_eq!(torch_support(torch, 8683).unwrap().item_id, 440);
    }

    #[test]
    fn farm_crops_survive_only_on_farmland() {
        let crop = BlockCoord::new(0, 65, 0);
        assert_eq!(
            drop_item_if_unsupported(crop, 6867, |position| {
                if position == crop.offset((0, -1, 0)) {
                    FARMLAND_FIRST + 7
                } else {
                    0
                }
            }),
            None
        );
        assert_eq!(
            drop_item_if_unsupported(crop, 6867, |_| 10),
            Some(Some(1065))
        );
        assert_eq!(
            drop_item_if_unsupported(crop, 12402, |_| 0),
            Some(Some(1378))
        );
        assert_eq!(
            drop_item_if_unsupported(crop, 16792, |_| 0),
            Some(Some(1439))
        );
    }

    #[test]
    fn pitcher_crop_upper_half_is_removed_without_a_second_drop() {
        let upper = BlockCoord::new(0, 66, 0);
        assert_eq!(
            drop_item_if_unsupported(upper, 16780, |position| {
                if position == upper.offset((0, -1, 0)) {
                    16781
                } else {
                    0
                }
            }),
            None
        );
        assert_eq!(drop_item_if_unsupported(upper, 16780, |_| 0), Some(None));
        assert_eq!(
            drop_item_if_unsupported(upper.offset((0, -1, 0)), 16781, |_| 0),
            Some(Some(1437))
        );
    }

    #[test]
    fn wooden_and_copper_doors_toggle_both_halves_but_iron_does_not() {
        let lower = 7254;
        let toggle = toggle_door(lower).unwrap();
        assert!(!toggle.clicked_upper);
        assert_eq!(toggle.clicked_state, 7252);
        assert_eq!(toggle.partner_state, 7244);

        let upper = door_partner_state(lower).unwrap();
        let toggle = toggle_door(upper).unwrap();
        assert!(toggle.clicked_upper);
        assert_eq!(toggle.clicked_state, upper ^ 2);
        assert_eq!(toggle.partner_state, lower ^ 2);
        assert!(toggle_door(31864).is_some());
        assert_eq!(toggle_door(8476), None);
    }

    #[test]
    fn door_placement_pairs_states_and_faces_the_player() {
        let (lower_south, upper_south) = door_placement(889, 0.0).unwrap();
        assert_eq!(lower_south, 7270);
        assert_eq!(upper_south, 7262);

        let (lower_north, upper_north) = door_placement(889, 180.0).unwrap();
        assert_eq!(lower_north, 7254);
        assert_eq!(upper_north, 7246);
        assert_eq!(door_placement(888, 0.0).unwrap().0, 8492);
    }

    #[test]
    fn oriented_doors_can_be_mined_and_only_the_lower_half_drops_an_item() {
        let (lower, upper) = door_placement(889, 0.0).unwrap();
        assert!(crate::domain::survival::break_time(lower, None).is_some());
        assert_eq!(
            crate::domain::survival::dropped_item(lower, None),
            Some(889)
        );
        assert!(crate::domain::survival::break_time(upper, None).is_some());
        assert_eq!(crate::domain::survival::dropped_item(upper, None), None);
    }

    #[test]
    fn chorus_plant_and_flower_require_end_stone_or_stem_support() {
        let end_stone = super::super::block_state::default_state("end_stone");
        let stem = super::super::block_state::default_state("chorus_plant");
        let flower = super::super::block_state::default_state("chorus_flower");
        let base = BlockCoord::new(4, 65, 4);
        let top = base.offset((0, 1, 0));

        assert_eq!(
            drop_item_if_unsupported(base, stem, |p| {
                if p == base.offset((0, -1, 0)) {
                    end_stone
                } else {
                    BLOCK_STATE_AIR
                }
            }),
            None
        );
        assert!(drop_item_if_unsupported(base, stem, |_| BLOCK_STATE_AIR).is_some());
        assert_eq!(
            drop_item_if_unsupported(top, flower, |p| if p == base { stem } else { 0 }),
            None
        );
        assert_eq!(
            drop_item_if_unsupported(top, flower, |_| BLOCK_STATE_AIR),
            Some(mc_registry::domain::item_registry::item_id(
                "chorus_flower"
            ))
        );
    }
}
