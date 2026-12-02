//! Las tablas de bloques de 26.3 (`data/minecraft`) cargan y se comportan
//! como en vanilla. Si la carpeta no está, los tests se saltan.

use std::path::PathBuf;
use std::sync::OnceLock;

use mc_loot::adapters::{load, JavaRandom, LoadReport};
use mc_loot::domain::{BlockSnapshot, LootContext, LootStack, ToolSnapshot};
use mc_loot::ports::WorldView;

fn data_root() -> Option<PathBuf> {
    project_data_root()
}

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
        .get_or_init(|| data_root().map(|root| load(&root).expect("el data pack carga")))
        .as_ref()
}

fn block(name: &str, properties: &[(&str, &str)]) -> BlockSnapshot {
    BlockSnapshot {
        name: format!("minecraft:{name}"),
        properties: properties
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

fn enchanted(item: &str, enchantment: &str, level: i32) -> ToolSnapshot {
    ToolSnapshot {
        item: format!("minecraft:{item}"),
        enchantments: vec![(format!("minecraft:{enchantment}"), level)],
    }
}

/// Cada semilla se mezcla antes de usarla: el primer `nextFloat` de `java.util.Random`
/// con semillas consecutivas sale casi igual, y las estadísticas no valdrían.
fn roll(table: &str, context: &LootContext, seed: i64) -> Vec<LootStack> {
    let report = report().unwrap();
    let mut random = JavaRandom::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64));
    report
        .tables
        .roll(&format!("minecraft:blocks/{table}"), context, &mut random)
        .expect("la tabla existe")
}

fn total(stacks: &[LootStack], item: &str) -> i32 {
    stacks
        .iter()
        .filter(|stack| stack.item == format!("minecraft:{item}"))
        .map(|stack| stack.count)
        .sum()
}

#[test]
fn every_vanilla_table_loads_without_errors() {
    let Some(report) = report() else { return };
    assert!(report.errors.is_empty(), "errores: {:?}", report.errors);
    let blocks = report
        .tables
        .ids()
        .filter(|id| id.starts_with("minecraft:blocks/"))
        .count();
    assert_eq!(blocks, 1201);
    // Lo único sin portar en las tablas de bloques es lo que depende de componentes.
    for name in report.unsupported.keys() {
        assert!(
            !name.starts_with("condition:") || !name.contains("match_tool"),
            "match_tool sin portar: {name}"
        );
    }
}

#[test]
fn diamond_ore_drops_a_diamond_or_itself_with_silk_touch() {
    if report().is_none() {
        return;
    }
    let pickaxe = ToolSnapshot::plain("minecraft:iron_pickaxe");
    let ore = block("diamond_ore", &[]);
    let context = LootContext {
        tool: Some(&pickaxe),
        block: Some(&ore),
        has_entity: true,
        ..LootContext::default()
    };
    assert_eq!(
        roll("diamond_ore", &context, 1),
        vec![LootStack::new("minecraft:diamond", 1)]
    );
    let silk = enchanted("iron_pickaxe", "silk_touch", 1);
    let context = LootContext {
        tool: Some(&silk),
        ..context
    };
    assert_eq!(
        roll("diamond_ore", &context, 1),
        vec![LootStack::new("minecraft:diamond_ore", 1)]
    );
}

#[test]
fn fortune_three_averages_about_2_2_diamonds() {
    if report().is_none() {
        return;
    }
    let fortune = enchanted("diamond_pickaxe", "fortune", 3);
    let context = LootContext {
        tool: Some(&fortune),
        ..LootContext::default()
    };
    let rolls = 4000;
    let sum: i32 = (0..rolls)
        .map(|seed| total(&roll("diamond_ore", &context, seed), "diamond"))
        .sum();
    let mean = f64::from(sum) / rolls as f64;
    // Vanilla: (1+1+2+3+4)/5 = 2.2 con fortuna III.
    assert!((2.1..2.3).contains(&mean), "media {mean}");
}

#[test]
fn ripe_wheat_drops_wheat_and_seeds_green_wheat_only_seeds() {
    if report().is_none() {
        return;
    }
    let ripe = block("wheat", &[("age", "7")]);
    let context = LootContext {
        block: Some(&ripe),
        ..LootContext::default()
    };
    let drops = roll("wheat", &context, 3);
    assert_eq!(total(&drops, "wheat"), 1);
    assert!((1..=4).contains(&total(&drops, "wheat_seeds")));
    let green = block("wheat", &[("age", "2")]);
    let context = LootContext {
        block: Some(&green),
        ..LootContext::default()
    };
    assert_eq!(
        roll("wheat", &context, 3),
        vec![LootStack::new("minecraft:wheat_seeds", 1)]
    );
}

#[test]
fn a_double_slab_drops_two() {
    if report().is_none() {
        return;
    }
    let double = block("stone_slab", &[("type", "double")]);
    let context = LootContext {
        block: Some(&double),
        ..LootContext::default()
    };
    assert_eq!(total(&roll("stone_slab", &context, 1), "stone_slab"), 2);
    let bottom = block("stone_slab", &[("type", "bottom")]);
    let context = LootContext {
        block: Some(&bottom),
        ..LootContext::default()
    };
    assert_eq!(total(&roll("stone_slab", &context, 1), "stone_slab"), 1);
}

#[test]
fn shears_keep_leaves_and_hands_sometimes_get_saplings() {
    if report().is_none() {
        return;
    }
    let shears = ToolSnapshot::plain("minecraft:shears");
    let context = LootContext {
        tool: Some(&shears),
        ..LootContext::default()
    };
    assert_eq!(
        roll("oak_leaves", &context, 1),
        vec![LootStack::new("minecraft:oak_leaves", 1)]
    );
    let saplings: i32 = (0..2000)
        .map(|seed| {
            total(
                &roll("oak_leaves", &LootContext::default(), seed),
                "oak_sapling",
            )
        })
        .sum();
    // 5 % por hoja.
    assert!((60..140).contains(&saplings), "retoños: {saplings}");
}

#[test]
fn an_explosion_destroys_most_cobblestone() {
    if report().is_none() {
        return;
    }
    let blast = LootContext {
        explosion_radius: Some(4.0),
        ..LootContext::default()
    };
    let survived: i32 = (0..4000)
        .map(|seed| total(&roll("cobblestone", &blast, seed), "cobblestone"))
        .sum();
    assert!((850..1150).contains(&survived), "1/4 sobrevive: {survived}");
}

struct Upper;

impl WorldView for Upper {
    fn block_at_offset(&self, _dx: i32, dy: i32, _dz: i32) -> Option<BlockSnapshot> {
        (dy == 1).then(|| block("large_fern", &[("half", "upper")]))
    }
}

#[test]
fn a_large_fern_checks_its_other_half() {
    if report().is_none() {
        return;
    }
    let shears = ToolSnapshot::plain("minecraft:shears");
    let lower = block("large_fern", &[("half", "lower")]);
    let context = LootContext {
        tool: Some(&shears),
        block: Some(&lower),
        world: Some(&Upper),
        ..LootContext::default()
    };
    assert_eq!(total(&roll("large_fern", &context, 1), "fern"), 2);
    let alone = LootContext {
        world: None,
        ..context
    };
    assert!(roll("large_fern", &alone, 1).is_empty());
}
