//! Qué características del data pack quedan sin portar, por dimensión.
//!
//! ```text
//! cargo run -p mc-network --example decoration_report -- original/src/data/minecraft
//! ```

use std::path::PathBuf;

use mc_network::domain::dimensions::Dimension;
use mc_network::domain::world_state::decorator_for;

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "original/src/data/minecraft".to_owned()));
    for dimension in Dimension::ALL {
        match decorator_for(&root, 0, dimension) {
            Ok(decorator) => {
                let mut missing: Vec<(&String, &usize)> = decorator.library().unsupported.iter().collect();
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
