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
fn wait_for(stream: &mut TcpStream, compressed: bool, id: u32) {
    loop {
        match read_packet(stream, compressed) {
            Some((found, _)) if found == id => return,
            Some(_) => {}
            None => panic!("el servidor no mandó el paquete {id:#x}"),
        }
    }
}

/// Entra al mundo como `name`
fn join(name: &str) -> (TcpStream, bool) {
    let mut stream = TcpStream::connect("127.0.0.1:25565").unwrap();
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
    wait_for(&mut stream, compressed, 0x0b);
    (stream, compressed)
}

/// Un huevo de oveja en la barra (casilla 36 del menú) pulsado contra el suelo en (0, 69, 0).
#[test]
#[ignore]
fn a_sheep_egg_pressed_on_the_floor_spawns_a_sheep() {
    let (mut stream, compressed) = join("EggTester");

    // Como el jugador real: modo creativo con /gamemode, y luego el huevo del menú creativo.
    let mut command = Vec::new();
    string(&mut command, "gamemode creative");
    send(&mut stream, compressed, 0x07, &command);

    // SetCreativeSlot: casilla 36 (primera de la barra) con un huevo de oveja (1283).
    let mut creative = Vec::new();
    creative.extend_from_slice(&36i16.to_be_bytes());
    varint(&mut creative, 1);
    varint(&mut creative, 1283);
    varint(&mut creative, 0);
    varint(&mut creative, 0);
    send(&mut stream, compressed, 0x39, &creative);

    // UseItemOn sobre (0, 69, 0), cara de arriba (1).
    let mut use_on = Vec::new();
    varint(&mut use_on, 0);
    use_on.extend_from_slice(&69i64.to_be_bytes());
    varint(&mut use_on, 1);
    use_on.extend_from_slice(&0.5f32.to_be_bytes());
    use_on.extend_from_slice(&1.0f32.to_be_bytes());
    use_on.extend_from_slice(&0.5f32.to_be_bytes());
    use_on.push(0);
    use_on.push(0);
    varint(&mut use_on, 7);
    send(&mut stream, compressed, 0x42, &use_on);

    stream
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    // AddEntity (0x01): id, uuid (16 bytes), tipo, x, y, z. Buscamos la oveja (114) en la casilla pulsada.
    let mut found = Vec::new();
    let mut ids = Vec::new();
    while let Some((id, body)) = read_packet(&mut stream, compressed) {
        ids.push(id);
        if id != 0x01 {
            continue;
        }
        let mut cursor = body.as_slice();
        let _entity_id = read_varint_slice(&mut cursor);
        cursor = &cursor[16..];
        let entity_type = read_varint_slice(&mut cursor);
        let x = f64::from_be_bytes(cursor[0..8].try_into().unwrap());
        let y = f64::from_be_bytes(cursor[8..16].try_into().unwrap());
        let z = f64::from_be_bytes(cursor[16..24].try_into().unwrap());
        found.push((entity_type, x, y, z));
    }
    println!(
        "EGG ids sin AddEntity: {:?}",
        ids.iter().filter(|id| **id != 0x01).collect::<Vec<_>>()
    );
    println!("EGG AddEntity: {found:?}");
    assert!(
        found.iter().any(|&(kind, x, y, z)| kind == 114
            && (x - 0.5).abs() < 0.01
            && (y - 70.0).abs() < 0.01
            && (z - 0.5).abs() < 0.01),
        "no apareció la oveja en (0.5, 70, 0.5)"
    );
}
