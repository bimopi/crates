"""Genera la tabla de biomas Bedrock 1.26.60 para `mc-bedrock`.

Lee `work/geyser-mappings/biomes.json` (MIT, GeyserMC), que asocia cada identificador de
bioma de Java 26.3 con su id de bioma de Bedrock, y escribe una constante Rust con ese
par por bioma. El orden de ids de Java lo pone el servidor en `REGISTRY_DATA`, así que
aquí no hace falta.

Salida:
    crates/mc-bedrock/src/domain/biome_table.rs

Uso:
    python -I tools/gen_bedrock_biome_table.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIOMES = ROOT / "work" / "geyser-mappings" / "biomes.json"
OUT = ROOT / "crates" / "mc-bedrock" / "src" / "domain" / "biome_table.rs"


def main():
    with BIOMES.open(encoding="utf-8") as handle:
        biomes = json.load(handle)

    lines = [
        "//! Generado por `tools/gen_bedrock_biome_table.py` desde `work/geyser-mappings/biomes.json`.",
        "//! No se edita a mano.",
        "",
        "/// Identificador de bioma de Java 26.3 y su id de bioma de Bedrock 1.26.60.",
        "pub const BEDROCK_BIOMES: &[(&str, u32)] = &[",
    ]
    for name in sorted(biomes):
        lines.append(f'    ("{name}", {biomes[name]["bedrock_id"]}),')
    lines.append("];")

    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{len(biomes)} biomas -> {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
