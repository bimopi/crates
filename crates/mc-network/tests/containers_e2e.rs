use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn varint(out: &mut Vec<u8>, mut value: u32) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn string(out: &mut Vec<u8>, text: &str) {
    varint(out, text.len() as u32);
    out.extend_from_slice(text.as_bytes());
}

fn send(stream: &mut TcpStream, compressed: bool, id: u32, body: &[u8]) {
    let mut payload = Vec::new();
    varint(&mut payload, id);
    payload.extend_from_slice(body);
    let mut frame = Vec::new();
    if compressed {
        let mut inner = Vec::new();
        varint(&mut inner, 0);
        inner.extend_from_slice(&payload);
        varint(&mut frame, inner.len() as u32);
        frame.extend_from_slice(&inner);
    } else {
        varint(&mut frame, payload.len() as u32);
        frame.extend_from_slice(&payload);
    }
    stream.write_all(&frame).unwrap();
}

fn read_varint(stream: &mut TcpStream) -> Option<u32> {
    let mut value = 0u32;
    let mut shift = 0;
    loop {
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte).ok()?;
        value |= u32::from(byte[0] & 0x7f) << shift;
        if byte[0] & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
    }
}

fn read_varint_slice(cursor: &mut &[u8]) -> u32 {
    let mut value = 0u32;
    let mut shift = 0;
    loop {
        let byte = cursor[0];
        *cursor = &cursor[1..];
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return value;
        }
        shift += 7;
    }
}

/// Lee un paquete del servidor y devuelve su id, o `None` si no llega nada a tiempo.
fn read_packet(stream: &mut TcpStream, compressed: bool) -> Option<(u32, Vec<u8>)> {
    let length = read_varint(stream)? as usize;
    let mut wire = vec![0u8; length];
    stream.read_exact(&mut wire).ok()?;
    let data = if compressed {
        let mut cursor = wire.as_slice();
        let mut data_length = 0usize;
        let mut shift = 0;
        loop {
            let byte = cursor[0];
            cursor = &cursor[1..];
            data_length |= usize::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                break;
            }
            shift += 7;
        }
        if data_length == 0 {
            cursor.to_vec()
        } else {
            let mut out = Vec::with_capacity(data_length);
            flate2::read::ZlibDecoder::new(cursor)
                .read_to_end(&mut out)
                .ok()?;
            out
        }
    } else {
        wire
    };
    let mut cursor = data.as_slice();
    let mut id = 0u32;
    let mut shift = 0;
    loop {
        let byte = cursor[0];
        cursor = &cursor[1..];
        id |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    Some((id, cursor.to_vec()))
}

/// Lee paquetes hasta el `id` pedido. Si el servidor se calla, falla con un mensaje claro.
fn wait_for(stream: &mut TcpStream, compressed: bool, id: u32) -> Vec<(u32, Vec<u8>)> {
    let mut seen = Vec::new();
    loop {
        match read_packet(stream, compressed) {
            Some((found, _)) if found == id => return seen,
            Some(packet) => seen.push(packet),
            None => panic!("el servidor no mandó el paquete {id:#x}"),
        }
    }
}

fn port() -> u16 {
    std::env::var("MC_TEST_PORT")
        .ok()
        .and_then(|port| port.parse().ok())
        .unwrap_or(25565)
}

/// Entra al mundo como `name`
fn join(name: &str) -> (TcpStream, bool, Vec<(u32, Vec<u8>)>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port())).unwrap();
    stream.set_nodelay(true).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut handshake = Vec::new();
    varint(&mut handshake, 777);
    string(&mut handshake, "localhost");
    handshake.extend_from_slice(&25565u16.to_be_bytes());
    varint(&mut handshake, 2);
    send(&mut stream, false, 0x00, &handshake);
    let mut login = Vec::new();
    string(&mut login, name);
    login.extend_from_slice(&[0u8; 16]);
    send(&mut stream, false, 0x00, &login);

    let mut compressed = false;
    loop {
        let (id, _) = read_packet(&mut stream, compressed).expect("login");
        if id == 0x03 {
            compressed = true;
        }
        if id == 0x02 {
            break;
        }
    }
    send(&mut stream, compressed, 0x03, &[]);
    wait_for(&mut stream, compressed, 0x0f);
    let mut known = Vec::new();
    varint(&mut known, 1);
    string(&mut known, "minecraft");
    string(&mut known, "core");
    string(&mut known, "26.3");
    send(&mut stream, compressed, 0x07, &known);
    wait_for(&mut stream, compressed, 0x03);
    send(&mut stream, compressed, 0x03, &[]);
    let seen = wait_for(&mut stream, compressed, 0x0b);
    (stream, compressed, seen)
}

fn item_id(name: &str) -> i32 {
    mc_registry::domain::item_registry::item_id(name).unwrap()
}

fn creative_slot(stream: &mut TcpStream, compressed: bool, slot: i16, item: i32, count: u32) {
    let mut body = Vec::new();
    body.extend_from_slice(&slot.to_be_bytes());
    varint(&mut body, count);
    varint(&mut body, item as u32);
    varint(&mut body, 0);
    varint(&mut body, 0);
    send(stream, compressed, 0x39, &body);
}

/// ContainerClick: contenedor, estado, casilla, botón, tipo, sin casillas cambiadas
/// y cursor vacío (`HashedStack` vacío = 0).
fn click(
    stream: &mut TcpStream,
    compressed: bool,
    container: u32,
    state: u32,
    slot: i16,
    button: i8,
    kind: u32,
) {
    let mut body = Vec::new();
    varint(&mut body, container);
    varint(&mut body, state);
    body.extend_from_slice(&slot.to_be_bytes());
    body.push(button as u8);
    varint(&mut body, kind);
    varint(&mut body, 0);
    body.push(0);
    send(stream, compressed, 0x12, &body);
}

/// Paquetes que llegan en el próximo `seconds`.
fn drain(stream: &mut TcpStream, compressed: bool, seconds: u64) -> Vec<(u32, Vec<u8>)> {
    stream
        .set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(seconds);
    let mut packets = Vec::new();
    while std::time::Instant::now() < until {
        if let Some(packet) = read_packet(stream, compressed) {
            packets.push(packet);
        }
    }
    packets
}

/// Entra, fabrica tablones en la rejilla 2×2, coloca un cofre y lo abre. Necesita
/// el servidor en marcha (`MC_TEST_PORT`).
#[test]
#[ignore]
fn crafting_in_the_2x2_grid_and_opening_a_chest() {
    let (mut stream, compressed, mut joined) = join("ChestTester");
    joined.extend(drain(&mut stream, compressed, 8));
    let ids: Vec<u32> = joined.iter().map(|(id, _)| *id).collect();
    // Experiencia, recetas del cortapiedras, libro y logros.
    for wanted in [0x69, 0x88, 0x4d, 0x4b, 0x85] {
        assert!(
            ids.contains(&wanted),
            "falta el paquete {wanted:#x} al entrar: {ids:x?}"
        );
    }
    let (_, position) = joined
        .iter()
        .rev()
        .find(|(id, _)| *id == 0x49)
        .expect("posición");
    let mut cursor = &position[..];
    let _teleport = read_varint_slice(&mut cursor);
    let y = f64::from_be_bytes(cursor[8..16].try_into().unwrap());
    // Confirma el teletransporte para que el servidor acepte lo que sigue.
    let mut accept = Vec::new();
    varint(&mut accept, 1);
    send(&mut stream, compressed, 0x00, &accept);

    // Tronco de roble en la casilla 9 y a la rejilla.
    creative_slot(&mut stream, compressed, 9, item_id("oak_log"), 2);
    drain(&mut stream, compressed, 1);
    click(&mut stream, compressed, 0, 99, 9, 0, 0); // estado viejo: el servidor resincroniza
    let after_pick = drain(&mut stream, compressed, 1);
    let (_, content) = after_pick
        .iter()
        .find(|(id, _)| *id == 0x12)
        .expect("contenido completo");
    let mut cursor = &content[..];
    let _container = read_varint_slice(&mut cursor);
    let state = read_varint_slice(&mut cursor);
    click(&mut stream, compressed, 0, state, 1, 0, 0);
    let after_place = drain(&mut stream, compressed, 1);
    // El resultado (casilla 0) son cuatro tablones.
    let planks = item_id("oak_planks") as u32;
    let result = after_place.iter().any(|(id, body)| {
        if *id != 0x14 {
            return false;
        }
        let mut cursor = &body[..];
        let container = read_varint_slice(&mut cursor);
        let _state = read_varint_slice(&mut cursor);
        let slot = i16::from_be_bytes([cursor[0], cursor[1]]);
        cursor = &cursor[2..];
        let count = read_varint_slice(&mut cursor);
        let item = read_varint_slice(&mut cursor);
        container == 0 && slot == 0 && count == 4 && item == planks
    });
    assert!(
        result,
        "no salió el resultado de los tablones: {:x?}",
        after_place.iter().map(|(id, _)| *id).collect::<Vec<_>>()
    );

    // Un cofre en la mano y sobre el suelo, al lado del jugador.
    creative_slot(&mut stream, compressed, 36, item_id("chest"), 1);
    drain(&mut stream, compressed, 1);
    let floor = (y - 1.0).floor() as i64;
    let mut opened = false;
    for x in [2i64, -2, 3, -3] {
        let pack = |x: i64, y: i64, z: i64| {
            ((x & 0x3ff_ffff) << 38) | ((z & 0x3ff_ffff) << 12) | (y & 0xfff)
        };
        let mut use_on = Vec::new();
        varint(&mut use_on, 0);
        use_on.extend_from_slice(&pack(x, floor, 0).to_be_bytes());
        varint(&mut use_on, 1);
        use_on.extend_from_slice(&0.5f32.to_be_bytes());
        use_on.extend_from_slice(&1.0f32.to_be_bytes());
        use_on.extend_from_slice(&0.5f32.to_be_bytes());
        use_on.push(0);
        use_on.push(0);
        varint(&mut use_on, 10);
        send(&mut stream, compressed, 0x42, &use_on);
        drain(&mut stream, compressed, 1);
        // Pulsar el cofre recién puesto lo abre.
        let mut open = Vec::new();
        varint(&mut open, 0);
        open.extend_from_slice(&pack(x, floor + 1, 0).to_be_bytes());
        varint(&mut open, 1);
        open.extend_from_slice(&0.5f32.to_be_bytes());
        open.extend_from_slice(&0.5f32.to_be_bytes());
        open.extend_from_slice(&0.5f32.to_be_bytes());
        open.push(0);
        open.push(0);
        varint(&mut open, 11);
        send(&mut stream, compressed, 0x42, &open);
        let answer = drain(&mut stream, compressed, 1);
        if answer.iter().any(|(id, _)| *id == 0x3c) {
            assert!(
                answer.iter().any(|(id, _)| *id == 0x12),
                "sin el contenido del cofre"
            );
            opened = true;
            break;
        }
    }
    assert!(opened, "ningún cofre se abrió");
}
