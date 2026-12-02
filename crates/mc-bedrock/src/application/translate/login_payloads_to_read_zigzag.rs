
/// Los seis paquetes del login Java inventado, como cuerpos (id + datos) en orden. El
/// puente los enmarca; los dos primeros van sin comprimir y el resto comprimidos.
pub fn login_payloads(name: &str, view_distance: i32) -> Vec<Vec<u8>> {
    let profile = OfflineProfiles.offline_profile(name);
    let mut payloads = Vec::new();

    // 1. Intention: protocolo 777, intención de jugar.
    let mut intention = Vec::new();
    put_var_u32(&mut intention, 0x00);
    put_var_u32(
        &mut intention,
        mc_network::domain::game_version::PROTOCOL_VERSION as u32,
    );
    put_string(&mut intention, "Crate");
    intention.extend_from_slice(&19132u16.to_be_bytes());
    put_var_u32(&mut intention, 2); // login
    payloads.push(intention);

    // 2. LoginHello con el nombre y un UUID estable (el del modo offline de vanilla).
    let mut hello = Vec::new();
    put_var_u32(&mut hello, 0x00);
    put_string(&mut hello, name);
    hello.extend_from_slice(&profile.id.to_be_bytes());
    payloads.push(hello);

    // 3. LoginAcknowledged.
    let mut acknowledged = Vec::new();
    put_var_u32(&mut acknowledged, 0x03);
    payloads.push(acknowledged);

    // 4. ConfigSelectKnownPacks con el pack vanilla core que acepta la sesión.
    let mut packs = Vec::new();
    put_var_u32(&mut packs, 0x07);
    put_var_u32(&mut packs, 1);
    put_string(&mut packs, "minecraft");
    put_string(&mut packs, "core");
    put_string(&mut packs, GAME_VERSION_NAME);
    payloads.push(packs);

    // 5. ConfigFinish.
    let mut finish = Vec::new();
    put_var_u32(&mut finish, 0x03);
    payloads.push(finish);

    // 6. ClientInformation con la distancia de visión del cliente.
    let mut info = Vec::new();
    put_var_u32(&mut info, 0x0e);
    put_string(&mut info, "en_us");
    info.push(view_distance.clamp(2, 32) as u8);
    payloads.push(info);

    payloads
}

/// Cuerpo de `ServerboundMovePlayerPacket` con posición, rotación y `on_ground`.
fn move_player_frame(x: f64, y: f64, z: f64, yaw: f32, pitch: f32, on_ground: bool) -> Vec<u8> {
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x1f); // posición + rotación
    payload.extend_from_slice(&x.to_be_bytes());
    payload.extend_from_slice(&y.to_be_bytes());
    payload.extend_from_slice(&z.to_be_bytes());
    payload.extend_from_slice(&yaw.to_be_bytes());
    payload.extend_from_slice(&pitch.to_be_bytes());
    payload.push(u8::from(on_ground));
    payload
}

fn f32_le(body: &[u8], offset: usize) -> Result<f32, TranslateError> {
    let bytes = body
        .get(offset..offset + 4)
        .ok_or(TranslateError::Malformed)?;
    Ok(f32::from_le_bytes(bytes.try_into().unwrap()))
}

pub(super) fn read_var_u64(reader: &mut Reader<'_>) -> Result<u64, TranslateError> {
    let mut value = 0u64;
    for shift in 0..10 {
        let byte = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
        value |= u64::from(byte & 0x7f) << (shift * 7);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(TranslateError::Malformed)
}

/// VarInt con signo (zigzag).
pub(super) fn read_zigzag(reader: &mut Reader<'_>) -> Result<i32, TranslateError> {
    let value = read_var_u64(reader)? as u32;
    Ok(((value >> 1) as i32) ^ -((value & 1) as i32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_network::application::codec::packet::encode_clientbound;
    use mc_network::domain::server_packets::{info_actions, PlayerInfoUpdate, ServerPacket};
    use mc_network::domain::Uuid;
    use mc_network::ports::JsonEncoder;
    use mc_network::application::codec::packet::{decode_serverbound, Decoded};
    use mc_network::domain::{ProtocolState, ServerboundPacket};
    use mc_protocol_java::application::wire::{write_string, write_varint};
include!("../translate/tests_status_to_el_registro_de_biomas.rs");
include!("../translate/tests_la_pantalla_de_carga_to_el_modo_de_supervivencia.rs");
include!("../translate/tests_un_zombie_en_su_to_cerrar_el_cofre_avisa.rs");
}
