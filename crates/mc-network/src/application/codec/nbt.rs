const TAG_END: u8 = 0;
const TAG_STRING: u8 = 8;
const TAG_COMPOUND: u8 = 10;

pub fn text_compound(text: &str) -> Vec<u8> {
    let mut out = vec![TAG_COMPOUND, TAG_STRING];
    out.extend_from_slice(&4u16.to_be_bytes());
    out.extend_from_slice(b"text");
    out.extend_from_slice(&(text.len() as u16).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
    out.push(TAG_END);
    out
}
