use std::fs;
use std::io;
use std::path::Path;

use crate::domain::mobs::{Mob, MobKind};
use crate::domain::world_state::ItemFrame;
use crate::domain::{BlockCoord, ItemStack, Uuid, WorldState};

/// Ajustes del mundo por defecto, usados cuando el archivo no los trae.
const DEFAULT_TIME: i64 = 0;
const DEFAULT_DIFFICULTY: i32 = 2;
const DEFAULT_WEATHER: i32 = 0;

pub fn load(path: &Path) -> io::Result<WorldState> {
    let mut world = WorldState::default();
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(world),
        Err(error) => return Err(error),
    };
    let mut time = None;
    let mut difficulty = None;
    let mut weather = None;
    let mut next_entity_id: i32 = 1;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix('@') {
            if world.apply_end_line(rest)
                || parse_entity_line(rest, path, &mut world, &mut next_entity_id)?
            {
                continue;
            }
            parse_setting(rest, path, &mut time, &mut difficulty, &mut weather)?;
            continue;
        }
        let values: Vec<i32> = line
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {error}", path.display()),
                )
            })?;
        let [x, y, z, state] = values[..] else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("línea inválida en {}: {line}", path.display()),
            ));
        };
        world.restore_block_state(BlockCoord::new(x, y, z), state);
    }
    world.restore_settings(
        time.unwrap_or(DEFAULT_TIME),
        difficulty.unwrap_or(DEFAULT_DIFFICULTY),
        weather.unwrap_or(DEFAULT_WEATHER),
    );
    Ok(world)
}

/// Parsea líneas `@mob` o `@item_frame`. Devuelve `true` si la línea era una de ellas.
fn parse_entity_line(
    rest: &str,
    path: &Path,
    world: &mut WorldState,
    next_entity_id: &mut i32,
) -> io::Result<bool> {
    let mut parts = rest.split_whitespace();
    let Some(key) = parts.next() else {
        return Ok(false);
    };
    let bad = |msg: &str| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {msg}", path.display()));
    match key {
        "mob" => {
            let kind_name = parts.next().ok_or_else(|| bad("mob sin tipo"))?;
            let x: f64 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| bad("mob sin x"))?;
            let y: f64 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| bad("mob sin y"))?;
            let z: f64 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| bad("mob sin z"))?;
            let health: f32 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| bad("mob sin vida"))?;
            let face: u8 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let peek: u8 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            if let Some(kind) = MobKind::from_name(kind_name) {
                let id = *next_entity_id;
                *next_entity_id = next_entity_id.wrapping_add(1);
                let mut mob = Mob::new(id, kind, x, y, z);
                mob.persistent = true;
                mob.health = health.clamp(0.5, kind.stats().max_health);
                mob.shulker_face = face.min(5);
                mob.shulker_peek = peek;
                world.restore_mob(mob);
            }
            Ok(true)
        }
        "item_frame" => {
            let x: i32 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| bad("marco sin x"))?;
            let y: i32 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| bad("marco sin y"))?;
            let z: i32 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| bad("marco sin z"))?;
            let facing: u8 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| bad("marco sin cara"))?;
            let item_name = parts.next().ok_or_else(|| bad("marco sin objeto"))?;
            let count: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
            let damage: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            if let Some(item_id) = mc_registry::domain::item_registry::item_id(item_name) {
                let id = *next_entity_id;
                *next_entity_id = next_entity_id.wrapping_add(1);
                let item = ItemStack::new(item_id, count.max(1)).with_damage(damage);
                world.restore_item_frame(ItemFrame {
                    entity_id: id,
                    uuid: Uuid::from_u128(0xF000_0000_0000_0000 | u128::from(id as u32)),
                    position: BlockCoord::new(x, y, z),
                    facing,
                    item,
                });
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Parsea una línea de ajuste `clave valor`. Las claves desconocidas se ignoran.
fn parse_setting(
    rest: &str,
    path: &Path,
    time: &mut Option<i64>,
    difficulty: &mut Option<i32>,
    weather: &mut Option<i32>,
) -> io::Result<()> {
    let mut parts = rest.split_whitespace();
    let Some(key) = parts.next() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("ajuste vacío en {}", path.display()),
        ));
    };
    let value = parts.next().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("ajuste sin valor en {}: @{rest}", path.display()),
        )
    })?;
    match key {
        "time" => {
            *time = Some(value.parse().map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {error}", path.display()),
                )
            })?)
        }
        "difficulty" => {
            *difficulty = Some(value.parse().map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {error}", path.display()),
                )
            })?)
        }
        "weather" => {
            *weather = Some(value.parse().map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {error}", path.display()),
                )
            })?)
        }
        _ => {}
    }
    Ok(())
}

pub fn save(path: &Path, world: &WorldState) -> io::Result<()> {
    write_rendered(path, &render(world))
}

/// El texto del archivo del mundo. Es lo único que necesita el mundo bloqueado: el
/// llamante puede soltar el candado antes de `write_rendered`, que hace la E/S y el
/// `fsync`, para que el tick y las sesiones no esperen al disco.
pub fn render(world: &WorldState) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(64 + world.override_count() * 20);
    // Escribir en un `String` no falla.
    let _ = writeln!(text, "@time {}", world.time());
    let _ = writeln!(text, "@difficulty {}", world.difficulty());
    let _ = writeln!(text, "@weather {}", world.weather());
    text.push_str(&world.end_settings_text());
    for mob in world.mobs() {
        if mob.persistent && mob.is_alive() {
            let _ = writeln!(
                text,
                "@mob {} {} {} {} {} {} {}",
                mob.kind.name(),
                mob.x,
                mob.y,
                mob.z,
                mob.health,
                mob.shulker_face,
                mob.shulker_peek
            );
        }
    }
    for frame in world.item_frames() {
        if frame.item.is_empty() {
            continue;
        }
        if let Some(name) = mc_registry::domain::item_registry::item_name(frame.item.item_id) {
            let _ = writeln!(
                text,
                "@item_frame {} {} {} {} {} {} {}",
                frame.position.x,
                frame.position.y,
                frame.position.z,
                frame.facing,
                name,
                frame.item.count,
                frame.item.damage()
            );
        }
    }
    // Con regiones, las ediciones viajan en el registro de su chunk y el archivo de
    // texto se queda con la cabecera (así se migran los mundos antiguos).
    if world.has_chunk_store() {
        return text;
    }
    for (position, state) in world.overrides() {
        let _ = writeln!(
            text,
            "{} {} {} {}",
            position.x, position.y, position.z, state
        );
    }
    text
}

pub fn write_rendered(path: &Path, text: &str) -> io::Result<()> {
    crate::adapters::atomic_file::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ruta única bajo el directorio temporal para no chocar entre pruebas.
    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("mc-world-file-{}-{}.txt", name, std::process::id()));
        path
    }

    #[test]
    fn guarda_y_carga_bloques_hora_dificultad_y_clima() {
        let path = temp_path("round-trip");
        let mut world = WorldState::default();
        world.restore_block_state(BlockCoord::new(1, 2, 3), 4);
        world.restore_block_state(BlockCoord::new(-5, 64, 7), 9);
        world.set_time(6000);
        world.set_difficulty(3);
        world.set_weather(1);

        save(&path, &world).expect("guardar");

        let mut loaded = load(&path).expect("cargar");
        assert_eq!(loaded.time(), 6000);
        assert_eq!(loaded.difficulty(), 3);
        assert_eq!(loaded.weather(), 1);
        assert_eq!(loaded.block_state(BlockCoord::new(1, 2, 3)), 4);
        assert_eq!(loaded.block_state(BlockCoord::new(-5, 64, 7)), 9);
        assert!(!loaded.take_dirty());

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn las_ediciones_del_texto_se_migran_a_las_regiones() {
        use crate::adapters::region_file::RegionStore;
        use std::sync::Arc;

        let path = temp_path("migracion");
        let mut regions = std::env::temp_dir();
        regions.push(format!("mc-world-file-regiones-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&regions);
        std::fs::write(&path, "@time 5\n1 2 3 4\n-20 64 40 9\n").expect("escribir");

        // Primer arranque con regiones: lee el texto, guarda las ediciones en su chunk
        // y el texto se queda con la cabecera.
        let mut world = load(&path).expect("cargar");
        world.set_chunk_store(Arc::new(RegionStore::open(&regions).expect("regiones")));
        world.load_stored_edits().expect("ediciones");
        assert_eq!(world.save_unsaved_chunks().expect("guardar"), 2);
        save(&path, &world).expect("guardar texto");
        let text = std::fs::read_to_string(&path).expect("leer");
        assert!(text.starts_with("@time 5\n"));
        assert_eq!(text.lines().count(), 3, "solo la cabecera: {text}");

        // Segundo arranque: las ediciones salen de las regiones.
        let mut world = load(&path).expect("cargar");
        assert_eq!(world.override_count(), 0);
        world.set_chunk_store(Arc::new(RegionStore::open(&regions).expect("regiones")));
        assert_eq!(world.load_stored_edits().expect("ediciones"), 2);
        assert_eq!(world.block_state(BlockCoord::new(1, 2, 3)), 4);
        assert_eq!(world.block_state(BlockCoord::new(-20, 64, 40)), 9);
        // Nada pendiente: lo cargado ya está guardado.
        assert!(world.take_unsaved_chunks().is_empty());

        std::fs::remove_file(&path).ok();
        let _ = std::fs::remove_dir_all(&regions);
    }

    #[test]
    fn un_archivo_de_solo_bloques_sigue_cargando() {
        let path = temp_path("solo-bloques");
        std::fs::write(&path, "1 2 3 4\n5 64 7 9\n").expect("escribir");

        let mut loaded = load(&path).expect("cargar");
        assert_eq!(loaded.time(), DEFAULT_TIME);
        assert_eq!(loaded.difficulty(), DEFAULT_DIFFICULTY);
        assert_eq!(loaded.weather(), DEFAULT_WEATHER);
        assert_eq!(loaded.block_state(BlockCoord::new(1, 2, 3)), 4);
        assert_eq!(loaded.block_state(BlockCoord::new(5, 64, 7)), 9);
        assert!(!loaded.take_dirty());

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn la_pelea_del_end_se_guarda_y_una_clave_desconocida_no_rompe_el_archivo() {
        use crate::domain::dimensions::Dimension;

        let path = temp_path("end-pelea");
        std::fs::write(
            &path,
            "@time 9\n@clave_vieja 3\n@dragon_dead 1\n@crystals 5\n@gateways 2\n@exit 1\n@gateway 96 75 0 1024 64 0 0\n8 9 10 11\n",
        )
        .expect("escribir");
        let mut loaded = load(&path).expect("cargar");
        assert_eq!(loaded.block_state(BlockCoord::new(8, 9, 10)), 11);
        assert!(loaded.dragon_defeated());
        let cfg = loaded
            .end_gateway_config(BlockCoord::new(96, 75, 0))
            .expect("gateway config");
        assert_eq!(cfg.exit, BlockCoord::new(1024, 64, 0));
        assert!(!cfg.exact);
        loaded.set_dimension(Dimension::End);
        save(&path, &loaded).expect("guardar");
        let again = load(&path).expect("recargar");
        assert!(again.dragon_defeated());
        assert_eq!(again.block_state(BlockCoord::new(8, 9, 10)), 11);
        assert_eq!(
            again
                .end_gateway_config(BlockCoord::new(96, 75, 0))
                .map(|c| (c.exit, c.exact)),
            Some((BlockCoord::new(1024, 64, 0), false))
        );
        let text = std::fs::read_to_string(&path).expect("leer");
        assert!(text.contains("@dragon_dead 1\n"));
        assert!(text.contains("@crystals 5\n"));
        assert!(text.contains("@gateways 2\n"));
        assert!(text.contains("@exit 1\n"));
        assert!(text.contains("@gateway 96 75 0 1024 64 0 0\n"));
        assert!(!text.contains("@clave_vieja"));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn guarda_y_carga_criaturas_persistentes_y_marcos_en_cualquier_dimension() {
        let path = temp_path("entidades-persistentes");
        let mut world = WorldState::default();
        let mut shulker = Mob::new(10, MobKind::Shulker, 12.5, 90.0, -4.5);
        shulker.persistent = true;
        shulker.health = 22.0;
        shulker.shulker_face = 2;
        shulker.shulker_peek = 30;
        world.restore_mob(shulker);

        // Un mob no persistente NO se guarda.
        world.restore_mob(Mob::new(11, MobKind::Enderman, 1.5, 64.0, 1.5));

        let elytra_id = mc_registry::domain::item_registry::item_id("elytra").expect("elytra");
        let elytra = ItemStack::one(elytra_id).with_damage(15);
        world.spawn_item_frame(12, BlockCoord::new(14, 92, -3), 4, elytra);

        save(&path, &world).expect("guardar");
        let mut loaded = load(&path).expect("cargar");
        assert!(!loaded.take_dirty());

        let mobs = loaded.mobs();
        assert_eq!(mobs.len(), 1);
        assert_eq!(mobs[0].kind, MobKind::Shulker);
        assert!(mobs[0].persistent);
        assert_eq!(mobs[0].health, 22.0);
        assert_eq!(mobs[0].shulker_face, 2);
        assert_eq!(mobs[0].shulker_peek, 30);

        let frames = loaded.item_frames();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].position, BlockCoord::new(14, 92, -3));
        assert_eq!(frames[0].facing, 4);
        assert_eq!(frames[0].item.item_id, elytra_id);
        assert_eq!(frames[0].item.damage(), 15);

        let mut next = 100;
        loaded.reassign_entity_ids(|| {
            next += 1;
            next - 1
        });
        assert_eq!(loaded.mobs()[0].entity_id, 100);
        assert_eq!(loaded.item_frames()[0].entity_id, 101);

        std::fs::remove_file(&path).ok();
    }
}
