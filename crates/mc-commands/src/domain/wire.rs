//! Lo mínimo del formato de red que hace falta para describir el árbol de comandos al
//! cliente (`ClientboundCommandsPacket`): VarInt y cadenas UTF-8 con su longitud.

pub fn write_varint(out: &mut Vec<u8>, value: i32) {
    let mut value = value as u32;
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

pub fn write_string(out: &mut Vec<u8>, text: &str) {
    write_varint(out, text.len() as i32);
    out.extend_from_slice(text.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints_use_seven_bits_per_byte() {
        let mut out = Vec::new();
        write_varint(&mut out, 300);
        assert_eq!(out, vec![0xac, 0x02]);
        out.clear();
        write_varint(&mut out, -1);
        assert_eq!(out, vec![0xff, 0xff, 0xff, 0xff, 0x0f]);
    }
}
