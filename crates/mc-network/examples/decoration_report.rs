//! Qué características del data pack quedan sin portar, por dimensión.
//!
//! ```text
//! cargo run -p mc-network --example decoration_report
//! ```
//!
//! Sin argumento usa `data/minecraft` (o `MC_DATA_DIR`).

use std::path::PathBuf;

use mc_network::adapters::data_pack::game_data_dir;
use mc_network::domain::dimensions::Dimension;
use mc_network::domain::world_state::decorator_for;

fn main() {
    let root = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            game_data_dir().expect("no hay datos: define MC_DATA_DIR o crea data/minecraft")
        });
    for dimension in Dimension::ALL {
        match decorator_for(&root, 0, dimension) {
            Ok(decorator) => {
                let mut missing: Vec<(&String, &usize)> =
                    decorator.library().unsupported.iter().collect();
                missing.sort();
                println!("{}: {} sin portar", dimension.key(), missing.len());
                for (kind, count) in missing {
                    println!("  {kind} ×{count}");
                }
            }
            Err(error) => println!("{}: {error}", dimension.key()),
        }
    }
}
