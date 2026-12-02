
struct Scratch {
    menu: [ItemStack; MENU_SLOTS],
    chest: Vec<ItemStack>,
    carried: ItemStack,
}

#[derive(Clone, Copy)]
enum Place {
    Chest(usize),
    Player(usize),
    Cursor,
}

fn apply_action(
    scratch: &mut Scratch,
    size: usize,
    window: i32,
    state_id: i32,
    action: &Action,
    frames: &mut Vec<Vec<u8>>,
    touched: &mut Vec<SlotInfo>,
) -> bool {
    match *action {
        Action::Move { amount, from, to } => transfer(
            scratch,
            size,
            window,
            state_id,
            i32::from(amount),
            from,
            to,
            frames,
            touched,
        ),
        Action::Swap { from, to } => {
            swap(scratch, size, window, state_id, from, to, frames, touched)
        }
    }
}

fn transfer(
    scratch: &mut Scratch,
    size: usize,
    window: i32,
    state_id: i32,
    amount: i32,
    from: SlotInfo,
    to: SlotInfo,
    frames: &mut Vec<Vec<u8>>,
    touched: &mut Vec<SlotInfo>,
) -> bool {
    let Some(source) = locate(size, from) else {
        return false;
    };
    let Some(dest) = locate(size, to) else {
        return false;
    };
    let src = stack_of(scratch, source);
    let dst = stack_of(scratch, dest);
    if src.is_empty() || amount <= 0 {
        return false;
    }
    let room = if dst.is_empty() {
        src.max_stack_size()
    } else if src.same_item_components(dst) {
        src.max_stack_size() - dst.count
    } else {
        return false;
    };
    if room <= 0 {
        return false;
    }
    let amount = amount.min(src.count).min(room);
    if !emit_transfer(
        scratch, size, window, state_id, amount, source, dest, src, frames,
    ) {
        return false;
    }
    let moved = src.with_count(amount);
    set_stack(scratch, source, src.shrink(amount));
    set_stack(
        scratch,
        dest,
        if dst.is_empty() {
            moved
        } else {
            dst.with_count(dst.count + amount)
        },
    );
    touched.push(from);
    touched.push(to);
    true
}

fn emit_transfer(
    scratch: &Scratch,
    size: usize,
    window: i32,
    state_id: i32,
    amount: i32,
    source: Place,
    dest: Place,
    src: ItemStack,
    frames: &mut Vec<Vec<u8>>,
) -> bool {
    let left = |slot| click(window, state_id, slot, 0);
    let right = |slot| click(window, state_id, slot, 1);
    match (source, dest) {
        (Place::Cursor, Place::Cursor) => false,
        (Place::Cursor, dest) => {
            let Some(slot) = java_slot(size, dest) else {
                return false;
            };
            if amount == src.count {
                frames.push(left(slot));
            } else {
                for _ in 0..amount {
                    frames.push(right(slot));
                }
            }
            true
        }
        (source, Place::Cursor) => {
            let Some(slot) = java_slot(size, source) else {
                return false;
            };
            if !scratch.carried.is_empty() && amount != src.count {
                return false;
            }
            if scratch.carried.is_empty() && amount == src.count {
                frames.push(left(slot));
            } else if scratch.carried.is_empty() {
                frames.push(left(slot));
                for _ in 0..(src.count - amount) {
                    frames.push(right(slot));
                }
            } else if amount
                == src
                    .count
                    .min(scratch.carried.max_stack_size() - scratch.carried.count)
            {
                frames.push(left(slot));
            } else {
                return false;
            }
            true
        }
        (source, dest) => {
            if !scratch.carried.is_empty() {
                return false;
            }
            let (Some(from), Some(to)) = (java_slot(size, source), java_slot(size, dest)) else {
                return false;
            };
            frames.push(left(from));
            if amount == src.count {
                frames.push(left(to));
            } else {
                for _ in 0..amount {
                    frames.push(right(to));
                }
                frames.push(left(from));
            }
            true
        }
    }
}

fn swap(
    scratch: &mut Scratch,
    size: usize,
    window: i32,
    state_id: i32,
    from: SlotInfo,
    to: SlotInfo,
    frames: &mut Vec<Vec<u8>>,
    touched: &mut Vec<SlotInfo>,
) -> bool {
    let (Some(source), Some(dest)) = (locate(size, from), locate(size, to)) else {
        return false;
    };
    if matches!(source, Place::Cursor)
        || matches!(dest, Place::Cursor)
        || !scratch.carried.is_empty()
    {
        return false;
    }
    let src = stack_of(scratch, source);
    let dst = stack_of(scratch, dest);
    if src.is_empty() && dst.is_empty() {
        return false;
    }
    if !src.is_empty() && !dst.is_empty() && src.same_item_components(dst) {
        return false;
    }
    let (Some(from_slot), Some(to_slot)) = (java_slot(size, source), java_slot(size, dest)) else {
        return false;
    };
    frames.push(click(window, state_id, from_slot, 0));
    frames.push(click(window, state_id, to_slot, 0));
    frames.push(click(window, state_id, from_slot, 0));
    set_stack(scratch, source, dst);
    set_stack(scratch, dest, src);
    touched.push(from);
    touched.push(to);
    true
}

fn locate(size: usize, info: SlotInfo) -> Option<Place> {
    let slot = usize::from(info.slot);
    match info.container {
        LEVEL_ENTITY if slot < size => Some(Place::Chest(slot)),
        HOTBAR if slot < 9 => Some(Place::Player(HOTBAR_MENU_START + slot)),
        INVENTORY if slot < 27 => Some(Place::Player(9 + slot)),
        COMBINED if slot < 9 => Some(Place::Player(HOTBAR_MENU_START + slot)),
        COMBINED if (9..36).contains(&slot) => Some(Place::Player(slot)),
        CURSOR if slot == 0 => Some(Place::Cursor),
        _ => None,
    }
}

fn java_slot(size: usize, place: Place) -> Option<i16> {
    let index = match place {
        Place::Chest(slot) => slot,
        Place::Player(menu) if (9..36).contains(&menu) => size + menu - 9,
        Place::Player(menu) if (36..45).contains(&menu) => size + 27 + menu - 36,
        Place::Cursor | Place::Player(_) => return None,
    };
    i16::try_from(index).ok()
}

fn stack_of(scratch: &Scratch, place: Place) -> ItemStack {
    match place {
        Place::Chest(slot) => scratch
            .chest
            .get(slot)
            .copied()
            .unwrap_or_else(ItemStack::empty),
        Place::Player(slot) => scratch
            .menu
            .get(slot)
            .copied()
            .unwrap_or_else(ItemStack::empty),
        Place::Cursor => scratch.carried,
    }
}

fn set_stack(scratch: &mut Scratch, place: Place, stack: ItemStack) {
    match place {
        Place::Chest(slot) => {
            if let Some(stored) = scratch.chest.get_mut(slot) {
                *stored = stack;
            }
        }
        Place::Player(slot) => {
            if let Some(stored) = scratch.menu.get_mut(slot) {
                *stored = stack;
            }
        }
        Place::Cursor => scratch.carried = stack,
    }
}

fn click(window: i32, state_id: i32, slot: i16, button: i8) -> Vec<u8> {
    let mut payload = Vec::new();
    varint::write(&mut payload, 0x12);
    varint::write(&mut payload, window);
    varint::write(&mut payload, state_id);
    payload.extend_from_slice(&slot.to_be_bytes());
    payload.push(button as u8);
    varint::write(&mut payload, 0);
    payload
}

fn group_touched(
    scratch: &Scratch,
    touched: &[SlotInfo],
    next_net_id: &mut i32,
) -> Vec<StackContainer> {
    let mut containers: Vec<StackContainer> = Vec::new();
    for info in touched {
        let Some(place) = locate(scratch.chest.len(), *info) else {
            continue;
        };
        let stack = stack_of(scratch, place);
        let amount = u8::try_from(stack.count.max(0)).unwrap_or(u8::MAX);
        let net_id = if stack.is_empty() {
            None
        } else if info.net_id > 0 {
            Some(info.net_id)
        } else {
            let id = *next_net_id;
            *next_net_id = next_net_id.wrapping_add(1).max(1);
            Some(id)
        };
        let slot = StackSlot {
            slot: info.slot,
            amount,
            net_id,
        };
        if let Some(container) = containers
            .iter_mut()
            .find(|container| container.container == info.container)
        {
            if let Some(existing) = container
                .slots
                .iter_mut()
                .find(|slot| slot.slot == info.slot)
            {
                *existing = slot;
            } else {
                container.slots.push(slot);
            }
        } else {
            containers.push(StackContainer {
                container: info.container,
                slots: vec![slot],
            });
        }
    }
    containers
}

fn parse_requests(body: &[u8]) -> Result<Vec<Request>, TranslateError> {
    let mut reader = Reader::new(body);
    let count = read_var_u64(&mut reader)?;
    if count > 32 {
        return Err(TranslateError::Malformed);
    }
    let mut requests = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let id = read_zigzag(&mut reader)?;
        let actions = read_var_u64(&mut reader)?;
        if actions > 32 {
            return Err(TranslateError::Malformed);
        }
        let mut parsed = Vec::with_capacity(actions as usize);
        for _ in 0..actions {
            parsed.push(parse_action(&mut reader)?);
        }
        let strings = read_var_u64(&mut reader)?;
        for _ in 0..strings {
            let len = read_var_u64(&mut reader)? as usize;
            reader.skip(len).map_err(|_| TranslateError::Malformed)?;
        }
        let _origin = read_zigzag(&mut reader)?;
        requests.push(Request {
            id,
            actions: parsed,
        });
    }
    Ok(requests)
}

fn parse_action(reader: &mut Reader<'_>) -> Result<Action, TranslateError> {
    match read_var_u64(reader)? {
        0 | 1 => {
            let _kind = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
            let amount = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
            let from = read_slot(reader)?;
            let to = read_slot(reader)?;
            Ok(Action::Move { amount, from, to })
        }
        2 => {
            let _kind = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
            let from = read_slot(reader)?;
            let to = read_slot(reader)?;
            Ok(Action::Swap { from, to })
        }
        _ => Err(TranslateError::Unsupported {
            id: play::ids::ITEM_STACK_REQUEST,
        }),
    }
}

fn read_slot(reader: &mut Reader<'_>) -> Result<SlotInfo, TranslateError> {
    let container = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        reader.skip(4).map_err(|_| TranslateError::Malformed)?;
    }
    let slot = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let bytes = reader
        .read_bytes(4)
        .map_err(|_| TranslateError::Malformed)?;
    let net_id = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    Ok(SlotInfo {
        container,
        slot,
        net_id,
    })
}
