use crate::domain::Uuid;

use super::varint;

pub fn write_string(out: &mut Vec<u8>, value: &str) {
    varint::write(out, value.len() as i32);
    out.extend_from_slice(value.as_bytes());
}

pub fn write_uuid(out: &mut Vec<u8>, uuid: Uuid) {
    out.extend_from_slice(&uuid.to_be_bytes());
}
