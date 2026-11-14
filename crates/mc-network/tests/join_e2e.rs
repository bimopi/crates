use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Instant;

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

fn send(stream: &mut TcpStream, id: u32, body: &[u8]) {
    let mut payload = Vec::new();
    varint(&mut payload, id);
    payload.extend_from_slice(body);
    let mut frame = Vec::new();
    varint(&mut frame, payload.len() as u32);
    frame.extend_from_slice(&payload);
    stream.write_all(&frame).unwrap();
}

fn read_varint(stream: &mut TcpStream) -> u32 {
    let mut value = 0u32;
    let mut shift = 0;
    loop {
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte).unwrap();
        value |= u32::from(byte[0] & 0x7f) << shift;
        if byte[0] & 0x80 == 0 {
            return value;
        }
        shift += 7;
    }
}

/// Lee un paquete completo y devuelve (id, bytes recibidos del paquete).
fn read_packet(stream: &mut TcpStream) -> (u32, usize) {
    let length = read_varint(stream) as usize;
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload).unwrap();
    let mut cursor = payload.as_slice();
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
    (id, length)
}

#[test]
#[ignore]
fn join_time_against_the_running_server() {
    let mut stream = TcpStream::connect("127.0.0.1:25565").unwrap();
    stream.set_nodelay(true).unwrap();
    stream.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();

    let mut handshake = Vec::new();
    varint(&mut handshake, 777);
    string(&mut handshake, "localhost");
    handshake.extend_from_slice(&25565u16.to_be_bytes());
    varint(&mut handshake, 2);
    send(&mut stream, 0x00, &handshake);

    let mut login = Vec::new();
    string(&mut login, "BenchJoin");
    login.extend_from_slice(&[0u8; 16]);
    send(&mut stream, 0x00, &login);

    loop {
        let (id, _) = read_packet(&mut stream);
        if id == 0x02 {
            break;
        }
    }
    send(&mut stream, 0x03, &[]);

    loop {
        let (id, _) = read_packet(&mut stream);
        if id == 0x0f {
            break;
        }
    }
    let mut known = Vec::new();
    varint(&mut known, 1);
    string(&mut known, "minecraft");
    string(&mut known, "core");
    string(&mut known, "26.3");
    send(&mut stream, 0x07, &known);

    loop {
        let (id, _) = read_packet(&mut stream);
        if id == 0x03 {
            break;
        }
    }
    let started = Instant::now();
    send(&mut stream, 0x03, &[]);

    let mut bytes = 0usize;
    let mut chunks = 0usize;
    let mut first_chunk = None;
    loop {
        let (id, length) = read_packet(&mut stream);
        bytes += length;
        if id == 0x2e {
            chunks += 1;
            if first_chunk.is_none() {
                first_chunk = Some(started.elapsed());
            }
        }
        if id == 0x0b {
            break;
        }
    }
    println!(
        "JOIN_E2E chunks={} bytes={} primer_chunk={:?} ultimo_lote={:?}",
        chunks,
        bytes,
        first_chunk.unwrap_or_default(),
        started.elapsed()
    );
}
