//! `Login` de Bedrock en modo offline: protocolo y nombre del jugador.
//!
//! El cuerpo es `i32 BE protocolo | VarInt longitud | petición`, y la petición
//! `u32 LE longitud | JSON de la cadena de certificados | u32 LE longitud | JWT del
//! cliente`. Los clientes nuevos envuelven la cadena en `{"Certificate": "..."}`. No se
//! verifican firmas (como el login Java offline): se busca `displayName` en los JWT de
//! la cadena y, si no, `ThirdPartyName` en el del cliente.

use super::bytes::{Bytes, ReadResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BedrockLogin {
    pub protocol: i32,
    pub name: Option<String>,
}

pub fn parse_login(body: &[u8]) -> ReadResult<BedrockLogin> {
    let mut bytes = Bytes::new(body);
    let protocol = bytes.i32_be()?;
    let length = bytes.var_u32()? as usize;
    let mut request = Bytes::new(bytes.take(length)?);
    let chain_length = request.u32_le()? as usize;
    let chain = String::from_utf8_lossy(request.take(chain_length)?).into_owned();
    let client = match request.u32_le() {
        Ok(length) => String::from_utf8_lossy(request.take(length as usize)?).into_owned(),
        Err(_) => String::new(),
    };
    let name = find_claim(&chain, "displayName").or_else(|| find_claim(&client, "ThirdPartyName"));
    Ok(BedrockLogin { protocol, name })
}

/// Busca `"clave":"valor"` en el contenido de cada JWT que aparezca en el texto.
fn find_claim(text: &str, claim: &str) -> Option<String> {
    let unescaped = text.replace("\\\"", "\"");
    for token in
        unescaped.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
    {
        let mut parts = token.split('.');
        let (Some(_), Some(payload), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let Some(decoded) = base64_url_decode(payload) else {
            continue;
        };
        let json = String::from_utf8_lossy(&decoded);
        if let Some(value) = json_string(&json, claim) {
            return Some(value);
        }
    }
    json_string(&unescaped, claim)
}

/// Valor de cadena de una clave en un JSON plano, sin un parser completo.
fn json_string(json: &str, key: &str) -> Option<String> {
    let pattern = format!("\"{key}\"");
    let start = json.find(&pattern)? + pattern.len();
    let rest = json[start..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    let value = &rest[..end];
    (!value.is_empty()).then(|| value.to_owned())
}

fn base64_url_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base64_url(bytes: &[u8]) -> String {
        const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n =
                chunk.iter().fold(0u32, |n, b| (n << 8) | u32::from(*b)) << (8 * (3 - chunk.len()));
            for i in 0..=chunk.len() {
                out.push(TABLE[((n >> (18 - 6 * i)) & 63) as usize] as char);
            }
        }
        out
    }

    fn jwt(payload: &str) -> String {
        format!(
            "{}.{}.firma",
            base64_url(b"{\"alg\":\"ES384\"}"),
            base64_url(payload.as_bytes())
        )
    }

    fn login(chain: &str, client: &str) -> Vec<u8> {
        let mut request = Vec::new();
        request.extend_from_slice(&(chain.len() as u32).to_le_bytes());
        request.extend_from_slice(chain.as_bytes());
        request.extend_from_slice(&(client.len() as u32).to_le_bytes());
        request.extend_from_slice(client.as_bytes());
        let mut body = 800i32.to_be_bytes().to_vec();
        super::super::bytes::put_var_u32(&mut body, request.len() as u32);
        body.extend_from_slice(&request);
        body
    }

    #[test]
    fn the_player_name_comes_from_the_identity_chain() {
        let chain = format!(
            "{{\"chain\":[\"{}\",\"{}\"]}}",
            jwt("{\"identityPublicKey\":\"x\"}"),
            jwt("{\"extraData\":{\"displayName\":\"Steve\",\"XUID\":\"\"}}")
        );
        let parsed = parse_login(&login(&chain, &jwt("{\"ThirdPartyName\":\"Otro\"}"))).unwrap();
        assert_eq!(parsed.protocol, 800);
        assert_eq!(parsed.name.as_deref(), Some("Steve"));
    }

    #[test]
    fn newer_clients_wrap_the_chain_in_a_certificate() {
        let inner = format!(
            "{{\"chain\":[\"{}\"]}}",
            jwt("{\"extraData\":{\"displayName\":\"Alex\"}}")
        );
        let chain = format!(
            "{{\"AuthenticationType\":2,\"Certificate\":\"{}\",\"Token\":\"\"}}",
            inner.replace('"', "\\\"")
        );
        let parsed = parse_login(&login(&chain, "")).unwrap();
        assert_eq!(parsed.name.as_deref(), Some("Alex"));
    }
}
