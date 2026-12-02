
fn span(origin: f64, delta: f64) -> (f64, f64) {
    if delta < 0.0 {
        (origin + delta, origin + 1.0)
    } else {
        (origin, origin + delta + 1.0)
    }
}

/// Barajado de Fisher-Yates con un xorshift: `@r` no tiene que ser criptográfico.
fn shuffle(items: &mut [usize], seed: u64) {
    let mut state = seed | 1;
    for index in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let other = (state % (index as u64 + 1)) as usize;
        items.swap(index, other);
    }
}

fn read_negation(reader: &mut StringReader) -> bool {
    reader.skip_whitespace();
    if reader.can_read() && reader.peek() == '!' {
        reader.skip();
        reader.skip_whitespace();
        true
    } else {
        false
    }
}

/// Lee un identificador (`minecraft:cow`, `#minecraft:skeletons`).
pub fn read_identifier(reader: &mut StringReader) -> String {
    let start = reader.cursor();
    while reader.can_read() {
        let c = reader.peek();
        if c.is_ascii_lowercase() || c.is_ascii_digit() || "_-.:/#".contains(c) {
            reader.skip();
        } else {
            break;
        }
    }
    reader.string()[start..reader.cursor()].to_owned()
}

/// Añade `minecraft:` a un identificador sin espacio de nombres.
pub fn qualify(id: &str) -> String {
    if let Some(tag) = id.strip_prefix('#') {
        return format!("#{}", qualify(tag));
    }
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

/// Salta un valor de opción que no se interpreta: entre llaves, corchetes o comillas,
/// o hasta la siguiente coma o corchete de cierre.
fn skip_value(reader: &mut StringReader) -> Result<(), CommandError> {
    let mut depth = 0i32;
    while reader.can_read() {
        let c = reader.peek();
        match c {
            '"' | '\'' => {
                reader.read_quoted_string()?;
                continue;
            }
            '{' | '[' => depth += 1,
            '}' | ']' if depth > 0 => depth -= 1,
            ',' | ']' if depth == 0 => return Ok(()),
            _ => {}
        }
        reader.skip();
    }
    Ok(())
}

/// `UUID.fromString`: cinco grupos hexadecimales separados por guiones.
pub fn parse_uuid(text: &str) -> Option<u128> {
    let parts: Vec<&str> = text.split('-').collect();
    if parts.len() != 5 || parts.iter().any(|part| part.is_empty() || part.len() > 16) {
        return None;
    }
    let widths = [32u32, 16, 16, 16, 48];
    let mut value: u128 = 0;
    for (part, bits) in parts.iter().zip(widths) {
        let group = u64::from_str_radix(part, 16).ok()?;
        let mask = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
        value = (value << bits) | u128::from(group & mask);
    }
    Some(value)
}

/// Formato canónico de un UUID (`8-4-4-4-12`).
pub fn format_uuid(uuid: u128) -> String {
    let hex = format!("{uuid:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(id: i32, name: &str, x: f64, mode: u8) -> Candidate {
        Candidate {
            id,
            uuid: id as u128,
            name: name.to_owned(),
            entity_type: "minecraft:player".to_owned(),
            is_player: true,
            x,
            y: 64.0,
            z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            gamemode: Some(mode),
            level: 0,
            tags: Vec::new(),
            team: None,
        }
    }

    fn parse(text: &str) -> EntitySelector {
        EntitySelector::parse(&mut StringReader::new(text)).unwrap()
    }

    #[test]
    fn nearest_random_and_all_pick_like_vanilla() {
        let players = vec![player(1, "Lejos", 50.0, 0), player(2, "Cerca", 2.0, 1), player(3, "Medio", 10.0, 0)];
        let origin = SelectorOrigin { y: 64.0, ..SelectorOrigin::default() };
        assert_eq!(parse("@p").select(&players, &origin), vec![1]);
        assert_eq!(parse("@a").select(&players, &origin).len(), 3);
        assert_eq!(parse("@a[sort=furthest,limit=2]").select(&players, &origin), vec![0, 2]);
        assert_eq!(parse("@r").select(&players, &origin).len(), 1);
        assert_eq!(parse("@a[gamemode=!survival]").select(&players, &origin), vec![1]);
        assert_eq!(parse("@a[distance=..10]").select(&players, &origin), vec![1, 2]);
        assert_eq!(parse("@a[name=Medio]").select(&players, &origin), vec![2]);
    }

    #[test]
    fn self_only_matches_the_executing_entity() {
        let players = vec![player(1, "Uno", 0.0, 0), player(2, "Dos", 0.0, 0)];
        let origin = SelectorOrigin {
            entity: Some(2),
            ..SelectorOrigin::default()
        };
        assert_eq!(parse("@s").select(&players, &origin), vec![1]);
        let console = SelectorOrigin::default();
        assert!(parse("@s").select(&players, &console).is_empty());
    }

    #[test]
    fn names_and_uuids_parse() {
        let players = vec![player(1, "Steve", 0.0, 0)];
        assert_eq!(parse("steve").select(&players, &SelectorOrigin::default()), vec![0]);
        let uuid = parse("00000000-0000-0000-0000-000000000001");
        assert_eq!(uuid.target, SelectorTarget::Uuid(1));
        assert_eq!(format_uuid(1), "00000000-0000-0000-0000-000000000001");
        assert!(EntitySelector::parse(&mut StringReader::new("NombreDemasiadoLargo")).is_err());
    }

    #[test]
    fn bad_options_report_their_key() {
        let error = EntitySelector::parse(&mut StringReader::new("@a[color=red]")).unwrap_err();
        assert_eq!(error.message.plain(), "Unknown option 'color'");
        assert!(EntitySelector::parse(&mut StringReader::new("@x")).is_err());
        assert!(EntitySelector::parse(&mut StringReader::new("@a[limit=0]")).is_err());
        assert!(EntitySelector::parse(&mut StringReader::new("@a[limit=2")).is_err());
    }

    #[test]
    fn type_player_restricts_to_players() {
        let selector = parse("@e[type=player]");
        assert!(!selector.includes_entities);
        let selector = parse("@e[type=!cow,nbt={a:[1,2]},limit=3]");
        assert!(selector.includes_entities);
        assert_eq!(selector.max_results, 3);
    }
}
