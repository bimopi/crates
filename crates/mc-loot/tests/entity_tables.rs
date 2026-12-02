//! Las tablas de criaturas reales de 26.3 (`minecraft:entities/*`): carne cocinada si
//! ardía, lo raro solo si la mató un jugador, Saqueo y la lana de la oveja. Si
//! `data/minecraft` no está, los tests se saltan.

use std::path::PathBuf;
use std::sync::OnceLock;

use mc_loot::adapters::{load, JavaRandom, LoadReport};
use mc_loot::domain::{EntitySnapshot, LootContext, LootStack, ToolSnapshot};

/// `data/minecraft` del proyecto. No mira el árbol de referencia.
fn project_data_root() -> Option<PathBuf> {
    let start = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    start.ancestors().take(6).find_map(|base| {
        let data = base.join("data").join("minecraft");
        data.is_dir().then(|| data)
    })
}

fn report() -> Option<&'static LoadReport> {
    static REPORT: OnceLock<Option<LoadReport>> = OnceLock::new();
    REPORT
        .get_or_init(|| {
            let root = project_data_root()?;
            Some(load(&root).expect("el data pack carga"))
        })
        .as_ref()
}

fn roll(table: &str, context: &LootContext, seed: i64) -> Vec<LootStack> {
    let mut random = JavaRandom::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64));
    report()
        .unwrap()
        .tables
        .roll(&format!("minecraft:entities/{table}"), context, &mut random)
        .expect("la tabla existe")
}

fn total(stacks: &[LootStack], item: &str) -> i32 {
    stacks
        .iter()
        .filter(|stack| stack.item == format!("minecraft:{item}"))
        .map(|stack| stack.count)
        .sum()
}

fn mob(name: &str) -> EntitySnapshot {
    EntitySnapshot {
        entity_type: format!("minecraft:{name}"),
        ..EntitySnapshot::default()
    }
}

#[test]
fn a_burning_cow_drops_cooked_beef() {
    if report().is_none() {
        return;
    }
    let cow = mob("cow");
    let context = LootContext {
        this_entity: Some(&cow),
        ..LootContext::default()
    };
    let raw: i32 = (0..200).map(|seed| total(&roll("cow", &context, seed), "beef")).sum();
    assert!(raw > 0);
    let burning = EntitySnapshot { on_fire: true, ..mob("cow") };
    let context = LootContext {
        this_entity: Some(&burning),
        ..LootContext::default()
    };
    let drops: Vec<LootStack> = (0..200).flat_map(|seed| roll("cow", &context, seed)).collect();
    assert_eq!(total(&drops, "beef"), 0);
    assert!(total(&drops, "cooked_beef") > 0);
}

#[test]
fn zombie_rare_drops_need_a_player_and_looting_adds_flesh() {
    if report().is_none() {
        return;
    }
    let zombie = mob("zombie");
    let by_mob = LootContext {
        this_entity: Some(&zombie),
        ..LootContext::default()
    };
    let rare = |context: &LootContext| -> i32 {
        (0..4000)
            .map(|seed| {
                let drops = roll("zombie", context, seed);
                total(&drops, "iron_ingot") + total(&drops, "carrot") + total(&drops, "potato")
            })
            .sum()
    };
    assert_eq!(rare(&by_mob), 0);
    let player = mob("player");
    let by_player = LootContext {
        killed_by_player: true,
        attacker: Some(&player),
        ..by_mob
    };
    let hits = rare(&by_player);
    // 2,5 % sin Saqueo: unos 100 de 4000.
    assert!((50..160).contains(&hits), "{hits}");

    let flesh = |context: &LootContext| -> i32 {
        (0..2000).map(|seed| total(&roll("zombie", context, seed), "rotten_flesh")).sum()
    };
    let looter = EntitySnapshot {
        mainhand: Some(ToolSnapshot {
            item: "minecraft:diamond_sword".into(),
            enchantments: vec![("minecraft:looting".into(), 3)],
        }),
        ..mob("player")
    };
    let with_looting = LootContext {
        attacker: Some(&looter),
        ..by_player
    };
    // Media de 1 sin Saqueo; con Saqueo III suma 1,5 de media.
    assert!(flesh(&with_looting) > flesh(&by_player) * 2);
}

#[test]
fn an_unsheared_white_sheep_drops_white_wool() {
    if report().is_none() {
        return;
    }
    let sheep = EntitySnapshot {
        components: vec![("minecraft:sheep/color".into(), "white".into())],
        sheared: Some(false),
        ..mob("sheep")
    };
    let context = LootContext {
        this_entity: Some(&sheep),
        ..LootContext::default()
    };
    let drops = roll("sheep", &context, 1);
    assert_eq!(total(&drops, "white_wool"), 1);
    assert!(total(&drops, "mutton") >= 1);
    let sheared = EntitySnapshot { sheared: Some(true), ..sheep };
    let context = LootContext {
        this_entity: Some(&sheared),
        ..LootContext::default()
    };
    assert_eq!(total(&roll("sheep", &context, 1), "white_wool"), 0);
}
