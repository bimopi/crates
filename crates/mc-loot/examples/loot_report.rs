//! Resumen de lo que carga y lo que falta portar del data pack.
//! `cargo run -p mc-loot --example loot_report -- <ruta a data/minecraft>`
fn main() {
    let root = std::env::args().nth(1).expect("ruta a data/minecraft");
    let report = mc_loot::adapters::load(std::path::Path::new(&root)).expect("carga");
    println!("tablas: {}", report.tables.len());
    for error in &report.errors {
        println!("error: {error}");
    }
    for (name, count) in &report.unsupported {
        println!("sin portar ({count}): {name}");
    }
}
