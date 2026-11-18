"""Genera formas Java 26.3 desde collisions.nbt de GeyserMC (MIT)."""

import gzip
from pathlib import Path

from gen_bedrock_block_table import parse_nbt

root = Path(__file__).resolve().parents[1]
data = parse_nbt(gzip.decompress((root / "work/geyser-mappings/collisions.nbt").read_bytes()))
indices, shapes = data["indices"], data["shapes"]
assert len(indices) == 35723 and all(0 <= i < len(shapes) for i in indices)
lines = ["// Generado por tools/gen_java_collision_table.py (GeyserMC, MIT).",
         "const COLLISION_INDICES: &[u16] = &["]
for i in range(0, len(indices), 24):
    lines.append("    " + ", ".join(map(str, indices[i:i + 24])) + ",")
lines.extend(["];", "const COLLISION_SHAPES: &[&[[f64; 6]]] = &["])
for shape in shapes:
    boxes = []
    for x, y, z, w, h, d in shape:
        bounds = [x-w/2, y-h/2, z-d/2, x+w/2, y+h/2, z+d/2]
        assert all(-0.5 <= v <= 1.5 for v in bounds)
        boxes.append("[" + ", ".join(map(repr, bounds)) + "]")
    lines.append("    &[" + ", ".join(boxes) + "],")
lines.append("];")
(root / "crates/mc-network/src/domain/tables/collision_table.rs").write_text("\n".join(lines) + "\n", encoding="utf-8")
