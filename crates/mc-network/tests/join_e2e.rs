use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Instant;

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

const THRESHOLD: usize = 256;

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

/// Envía un paquete; comprimido cuando el servidor ya activó la compresión.
fn send(stream: &mut TcpStream, compressed: bool, id: u32, body: &[u8]) {
    let mut payload = Vec::new();
    varint(&mut payload, id);
    payload.extend_from_slice(body);
    let mut frame = Vec::new();
    if compressed {
        let mut inner = Vec::new();
        if payload.len() < THRESHOLD {
            varint(&mut inner, 0);
            inner.extend_from_slice(&payload);
        } else {
            varint(&mut inner, payload.len() as u32);
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(&payload).unwrap();
            inner.extend_from_slice(&encoder.finish().unwrap());
        }
        varint(&mut frame, inner.len() as u32);
        frame.extend_from_slice(&inner);
    } else {
        varint(&mut frame, payload.len() as u32);
        frame.extend_from_slice(&payload);
    }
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

/// Lee un paquete. Devuelve (id, bytes en el cable, bytes sin comprimir).
fn read_packet(stream: &mut TcpStream, compressed: bool) -> (u32, usize, usize) {
    let length = read_varint(stream) as usize;
    let mut wire = vec![0u8; length];
    stream.read_exact(&mut wire).unwrap();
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
            ZlibDecoder::new(cursor).read_to_end(&mut out).unwrap();
            out
        }
    } else {
        wire.clone()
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
    (id, length, data.len())
}

#[test]
#[ignore]
fn join_time_against_the_running_server() {
    let mut stream = TcpStream::connect("127.0.0.1:25565").unwrap();
    stream.set_nodelay(true).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(120)))
        .unwrap();

    let mut handshake = Vec::new();
    varint(&mut handshake, 777);
    string(&mut handshake, "localhost");
    handshake.extend_from_slice(&25565u16.to_be_bytes());
    varint(&mut handshake, 2);
    send(&mut stream, false, 0x00, &handshake);

    let mut login = Vec::new();
    string(&mut login, "BenchJoin");
    login.extend_from_slice(&[0u8; 16]);
    send(&mut stream, false, 0x00, &login);

    let mut compressed = false;
    loop {
        let (id, _, _) = read_packet(&mut stream, compressed);
        if id == 0x03 {
            compressed = true;
        }
        if id == 0x02 {
            break;
        }
    }
    send(&mut stream, compressed, 0x03, &[]);

    loop {
        let (id, _, _) = read_packet(&mut stream, compressed);
        if id == 0x0f {
            break;
        }
    }
    let mut known = Vec::new();
    varint(&mut known, 1);
    string(&mut known, "minecraft");
    string(&mut known, "core");
    string(&mut known, "26.3");
    send(&mut stream, compressed, 0x07, &known);

    loop {
        let (id, _, _) = read_packet(&mut stream, compressed);
        if id == 0x03 {
            break;
        }
    }
    let started = Instant::now();
    send(&mut stream, compressed, 0x03, &[]);

    let mut wire_bytes = 0usize;
    let mut plain_bytes = 0usize;
    let mut chunks = 0usize;
    let mut first_chunk = None;
    loop {
        let (id, wire, plain) = read_packet(&mut stream, compressed);
        wire_bytes += wire;
        plain_bytes += plain;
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
        "JOIN_E2E chunks={} cable={} sin_comprimir={} primer_chunk={:?} ultimo_lote={:?}",
        chunks,
        wire_bytes,
        plain_bytes,
        first_chunk.unwrap_or_default(),
        started.elapsed()
    );
}
