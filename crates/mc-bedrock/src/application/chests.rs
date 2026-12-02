//! Cofre de Bedrock encima de la sesión Java.
//!
//! Java abre con `OpenScreen` y manda el contenido. La posición es el último bloque que
//! el teléfono usó: el `BlockEvent` de la tapa se difunde a los demás, no a quien abre.
//! Si ese aviso llega igual, también sirve. Bedrock quiere `ContainerOpen` y después
//! `InventoryContent` de esa ventana. El teléfono mueve objetos con `ItemStackRequest`;
//! cada toma o intercambio se vuelve un `ContainerClick` de la misma ventana, así que
//! el cofre guardado es el de la sesión y un cliente Java ve las mismas pilas.

use mc_network::application::codec::item;
use mc_network::application::codec::position;
use mc_network::application::codec::reader::Reader;
use mc_network::application::codec::varint;
use mc_network::domain::inventory::{HOTBAR_MENU_START, MENU_SLOTS};
use mc_network::domain::ItemStack;

use super::play::{self, StackContainer, StackSlot};
use super::translate::{read_var_u64, read_zigzag, PlayState, TranslateError};

/// Tipo de `ContainerOpen` para un cofre, un barril o un cofre doble.
const CHEST_KIND: u8 = 0;
/// Tipo de `ContainerClose` que el cliente acepta como «ya no hay ventana».
const CLOSE_KIND: u8 = 247; // −9

const LEVEL_ENTITY: u8 = 7;
const COMBINED: u8 = 12;
const HOTBAR: u8 = 28;
const INVENTORY: u8 = 29;
const CURSOR: u8 = 59;

/// Menú genérico de 1 a 6 filas (`MenuType` 0..=5): cofre, barril, cofre de ender o cofre doble.
fn chest_rows(menu_type: i32) -> Option<usize> {
    match menu_type {
        0..=5 => Some(menu_type as usize + 1),
        _ => None,
    }
}

pub(super) struct OpenChest {
    window: i32,
    size: usize,
    position: Option<(i32, i32, i32)>,
    pub(super) slots: Vec<ItemStack>,
    filled: bool,
    announced: bool,
    state_id: i32,
}

impl OpenChest {
    fn new(window: i32, rows: usize) -> Self {
        let size = rows * 9;
        Self {
            window,
            size,
            position: None,
            slots: vec![ItemStack::empty(); size],
            filled: false,
            announced: false,
            state_id: 0,
        }
    }
}

/// `Some` si este paquete Java es de la ventana del cofre (aunque no produzca nada).
/// `None` si el puente debe seguir con el inventario del jugador.
pub(super) fn from_java(
    java_id: i32,
    body: &[u8],
    state: &mut PlayState,
) -> Result<Option<Vec<super::game::GamePacket>>, TranslateError> {
    match java_id {
        0x3c => Ok(Some(open_screen(body, state)?)),
        0x11 => Ok(Some(close_from_java(body, state)?)),
        0x07 => Ok(Some(block_event(body, state)?)),
        0x12 => content_from_java(body, state),
        0x14 => slot_from_java(body, state),
        _ => Ok(None),
    }
}

fn open_screen(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Vec<super::game::GamePacket>, TranslateError> {
    let mut reader = Reader::new(body);
    let window = reader
        .read_varint()
        .map_err(|_| TranslateError::Malformed)?;
    let menu_type = reader
        .read_varint()
        .map_err(|_| TranslateError::Malformed)?;
    let mut title = mc_protocol_java::application::wire::Reader::new(reader.rest());
    mc_protocol_java::application::wire::skip_network_nbt(&mut title)
        .map_err(|_| TranslateError::Malformed)?;
    let Some(rows) = chest_rows(menu_type) else {
        return Ok(dismiss(state));
    };
    let packets = dismiss(state);
    let mut chest = OpenChest::new(window, rows);
    chest.position = state.last_block;
    state.open_chest = Some(chest);
    Ok(packets)
}

fn close_from_java(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Vec<super::game::GamePacket>, TranslateError> {
    let mut reader = Reader::new(body);
    let window = reader
        .read_varint()
        .map_err(|_| TranslateError::Malformed)?;
    let Some(open) = state.open_chest.as_ref() else {
        return Ok(Vec::new());
    };
    if open.window != window {
        return Ok(Vec::new());
    }
    Ok(dismiss(state))
}

fn block_event(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Vec<super::game::GamePacket>, TranslateError> {
    let mut reader = Reader::new(body);
    let packed = reader.read_i64().map_err(|_| TranslateError::Malformed)?;
    let action = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let param = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    if action != 1 || param == 0 {
        return Ok(Vec::new());
    }
    let at = position::unpack(packed);
    {
        let Some(open) = state.open_chest.as_mut() else {
            return Ok(Vec::new());
        };
        if open.position.is_some() {
            return Ok(Vec::new());
        }
        open.position = Some((at.x, at.y, at.z));
    }
    Ok(announce(state))
}

fn content_from_java(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Option<Vec<super::game::GamePacket>>, TranslateError> {
    let mut reader = Reader::new(body);
    let window = reader
        .read_varint()
        .map_err(|_| TranslateError::Malformed)?;
    if window == 0 {
        return Ok(None);
    }
    let state_id = reader
        .read_varint()
        .map_err(|_| TranslateError::Malformed)?;
    let count = reader
        .read_varint()
        .map_err(|_| TranslateError::Malformed)?;
    if !(0..=128).contains(&count) {
        return Err(TranslateError::Malformed);
    }
    let mut slots = Vec::with_capacity(count as usize);
    for _ in 0..count {
        slots.push(item::read(&mut reader).map_err(|_| TranslateError::Malformed)?);
    }
    let carried = item::read(&mut reader).map_err(|_| TranslateError::Malformed)?;
    let size = {
        let Some(open) = state.open_chest.as_mut() else {
            return Ok(Some(Vec::new()));
        };
        if open.window != window {
            return Ok(Some(Vec::new()));
        }
        open.state_id = state_id;
        let size = open.size;
        for (index, stack) in slots.iter().take(size).enumerate() {
            open.slots[index] = *stack;
        }
        open.filled = true;
        size
    };
    state.carried = carried;
    let mut packets = apply_player_tail(state, size, &slots);
    packets.extend(announce(state));
    Ok(Some(packets))
}

fn slot_from_java(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Option<Vec<super::game::GamePacket>>, TranslateError> {
    let mut reader = Reader::new(body);
    let window = reader
        .read_varint()
        .map_err(|_| TranslateError::Malformed)?;
    if window == 0 {
        return Ok(None);
    }
    let state_id = reader
        .read_varint()
        .map_err(|_| TranslateError::Malformed)?;
    let slot = reader.read_i16().map_err(|_| TranslateError::Malformed)?;
    let stack = item::read(&mut reader).map_err(|_| TranslateError::Malformed)?;
    enum Update {
        Chest { announced: bool },
        Player(usize),
        None,
    }
    let update = {
        let Some(open) = state.open_chest.as_mut() else {
            return Ok(Some(Vec::new()));
        };
        if open.window != window {
            return Ok(Some(Vec::new()));
        }
        open.state_id = state_id;
        let size = open.size;
        match usize::try_from(slot).ok() {
            Some(index) if index < size => {
                open.slots[index] = stack;
                Update::Chest {
                    announced: open.announced,
                }
            }
            Some(index) => player_menu_index(size, index).map_or(Update::None, Update::Player),
            None => Update::None,
        }
    };
    match update {
        Update::Chest { announced: true } if state.started => {
            let packets = u8::try_from(window).map_or(Vec::new(), |window| {
                vec![play::inventory_slot(window, slot as u32, stack, state.map)]
            });
            return Ok(Some(packets));
        }
        Update::Chest { .. } | Update::None => return Ok(Some(Vec::new())),
        Update::Player(index) => {
            if state.menu[index] == stack {
                return Ok(Some(Vec::new()));
            }
            state.menu[index] = stack;
            state.inventory_known = true;
            Ok(Some(state.inventory_packets()))
        }
    }
}

fn apply_player_tail(
    state: &mut PlayState,
    size: usize,
    slots: &[ItemStack],
) -> Vec<super::game::GamePacket> {
    if slots.len() < size + 36 {
        return Vec::new();
    }
    let mut changed = false;
    for local in 0..36 {
        let Some(index) = player_menu_index(size, size + local) else {
            continue;
        };
        let stack = slots[size + local];
        if state.menu[index] != stack {
            state.menu[index] = stack;
            changed = true;
        }
    }
    if !changed {
        return Vec::new();
    }
    state.inventory_known = true;
    state.inventory_packets()
}

fn player_menu_index(size: usize, slot: usize) -> Option<usize> {
    let local = slot.checked_sub(size)?;
    match local {
        0..=26 => Some(9 + local),
        27..=35 => Some(HOTBAR_MENU_START + local - 27),
        _ => None,
    }
}

fn announce(state: &mut PlayState) -> Vec<super::game::GamePacket> {
    if !state.started {
        return Vec::new();
    }
    let map = state.map;
    let Some(open) = state.open_chest.as_mut() else {
        return Vec::new();
    };
    if open.announced || !open.filled {
        return Vec::new();
    }
    let Some(position) = open.position else {
        return Vec::new();
    };
    let Ok(window) = u8::try_from(open.window) else {
        return Vec::new();
    };
    open.announced = true;
    let slots = open.slots.clone();
    vec![
        play::container_open(window, CHEST_KIND, position),
        play::inventory_content(u32::from(window), &slots, map),
    ]
}

fn dismiss(state: &mut PlayState) -> Vec<super::game::GamePacket> {
    let Some(open) = state.open_chest.take() else {
        return Vec::new();
    };
    if open.announced && state.started {
        if let Ok(window) = u8::try_from(open.window) {
            return vec![play::container_close(window, CLOSE_KIND, true)];
        }
    }
    Vec::new()
}

/// `ContainerClose` del teléfono: cierra la ventana Java y contesta con tipo −9.
pub(super) fn container_close(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let window = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let _kind = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let _server = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    state.open_chest = None;
    if state.started {
        state
            .outbound
            .push(play::container_close(window, CLOSE_KIND, false));
    }
    let mut payload = Vec::new();
    varint::write(&mut payload, 0x13);
    varint::write(&mut payload, i32::from(window));
    Ok(vec![payload])
}

#[derive(Clone, Copy)]
struct SlotInfo {
    container: u8,
    slot: u8,
    net_id: i32,
}

enum Action {
    Move {
        amount: u8,
        from: SlotInfo,
        to: SlotInfo,
    },
    Swap {
        from: SlotInfo,
        to: SlotInfo,
    },
}

struct Request {
    id: i32,
    actions: Vec<Action>,
}

/// `ItemStackRequest` → clics Java. La respuesta sale por `outbound` para que el teléfono
/// no deshaga el movimiento. Sin cofre abierto, el paquete se cuenta como no soportado.
pub(super) fn item_stack_request(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Vec<Vec<u8>>, TranslateError> {
    if state.open_chest.is_none() {
        return Err(TranslateError::Unsupported {
            id: play::ids::ITEM_STACK_REQUEST,
        });
    }
    let requests = parse_requests(body)?;
    let mut frames = Vec::new();
    let mut responses = Vec::new();
    for request in requests {
        let reply = request.id < 0 && request.id % 2 != 0;
        match apply_request(state, &request.actions) {
            Some(outcome) => {
                frames.extend(outcome.frames);
                if reply {
                    responses.push(play::item_stack_response(
                        request.id,
                        true,
                        &outcome.containers,
                    ));
                }
            }
            None => {
                if reply {
                    responses.push(play::item_stack_response(request.id, false, &[]));
                }
            }
        }
    }
    state.outbound.extend(responses);
    Ok(frames)
}

struct Outcome {
    frames: Vec<Vec<u8>>,
    containers: Vec<StackContainer>,
}

fn apply_request(state: &mut PlayState, actions: &[Action]) -> Option<Outcome> {
    let (size, window, state_id, chest) = {
        let open = state.open_chest.as_ref()?;
        (open.size, open.window, open.state_id, open.slots.clone())
    };
    let mut scratch = Scratch {
        menu: state.menu,
        chest,
        carried: state.carried,
    };
    let mut frames = Vec::new();
    let mut touched = Vec::new();
    for action in actions {
        if !apply_action(
            &mut scratch,
            size,
            window,
            state_id,
            action,
            &mut frames,
            &mut touched,
        ) {
            return None;
        }
    }
    let containers = group_touched(&scratch, &touched, &mut state.next_net_id);
    state.menu = scratch.menu;
    state.carried = scratch.carried;
    state.inventory_known = true;
    if let Some(open) = state.open_chest.as_mut() {
        open.slots = scratch.chest;
    }
    Some(Outcome { frames, containers })
}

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
