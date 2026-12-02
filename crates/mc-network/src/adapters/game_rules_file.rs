//! `data/minecraft/game_rules.dat` de Java 26.3: NBT big-endian comprimido con gzip.
use std::io::{self, Read, Write};
use std::path::Path;

use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use mc_commands::domain::gamerules::{GameRules, RuleValue, GAME_RULES};

const DATA_VERSION: i32 = 5023;

pub fn save(path: &Path, rules: &GameRules) -> io::Result<()> {
    let mut nbt = b"\x0a\x00\x00\x0a\x00\x04data".to_vec();
    for spec in GAME_RULES {
        let value = rules.get(spec.id).unwrap_or(spec.default);
        let name = format!("minecraft:{}", spec.id);
        nbt.push(match value {
            RuleValue::Bool(_) => 1,
            RuleValue::Int(_) => 3,
        });
        nbt.extend_from_slice(&(name.len() as u16).to_be_bytes());
        nbt.extend_from_slice(name.as_bytes());
        match value {
            RuleValue::Bool(value) => nbt.push(u8::from(value)),
            RuleValue::Int(value) => nbt.extend_from_slice(&value.to_be_bytes()),
        }
    }
    nbt.extend_from_slice(b"\x00\x03\x00\x0bDataVersion");
    nbt.extend_from_slice(&DATA_VERSION.to_be_bytes());
    nbt.push(0);
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    gzip.write_all(&nbt)?;
    super::atomic_file::write_bytes(path, &gzip.finish()?)
}

fn read<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn name(input: &mut impl Read) -> io::Result<String> {
    let mut bytes = vec![0; usize::from(u16::from_be_bytes(read(input)?))];
    input.read_exact(&mut bytes)?;
    String::from_utf8(bytes).map_err(io::Error::other)
}

pub fn load(path: &Path) -> io::Result<GameRules> {
    let mut input = GzDecoder::new(std::fs::File::open(path)?).take(128 * 1024);
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "game_rules.dat inválido o de otra versión",
        )
    };
    if read::<1>(&mut input)? != [10] || !name(&mut input)?.is_empty() {
        return Err(invalid());
    }
    let mut rules = GameRules::default();
    let (mut data, mut version) = (false, false);
    loop {
        let [tag] = read(&mut input)?;
        if tag == 0 {
            break;
        }
        match (tag, name(&mut input)?.as_str()) {
            (3, "DataVersion") if !version => {
                if i32::from_be_bytes(read(&mut input)?) != DATA_VERSION {
                    return Err(invalid());
                }
                version = true;
            }
            (10, "data") if !data => {
                data = true;
                loop {
                    let [tag] = read(&mut input)?;
                    if tag == 0 {
                        break;
                    }
                    let key = name(&mut input)?;
                    let value = match tag {
                        1 => RuleValue::Bool(read::<1>(&mut input)?[0] != 0),
                        3 => RuleValue::Int(i32::from_be_bytes(read(&mut input)?)),
                        _ => return Err(invalid()),
                    };
                    rules.set(key.strip_prefix("minecraft:").unwrap_or(&key), value);
                }
            }
            _ => return Err(invalid()),
        }
    }
    let mut tail = [0];
    if !data || !version || input.read(&mut tail)? != 0 {
        return Err(invalid());
    }
    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_rules_nbt_round_trip() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-game-rules-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let path = dir.join("game_rules.dat");
        let mut rules = GameRules::default();
        assert!(rules.set("keep_inventory", RuleValue::Bool(true)));
        assert!(rules.set("random_tick_speed", RuleValue::Int(7)));
        save(&path, &rules)?;
        assert_eq!(load(&path)?.to_text(), rules.to_text());
        std::fs::remove_file(path)?;
        std::fs::remove_dir(dir)
    }
}
