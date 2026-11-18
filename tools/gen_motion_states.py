"""Genera `motion_states.rs`: qué estados de bloque cuentan para los mapas de altura.

Uso:
    python -I -X utf8 tools/gen_motion_states.py original/src/data/minecraft \
        > crates/mc-network/src/domain/tables/motion_states.rs

Lee `blocks.json` y los tags `blocks_motion_in_heightmap` y
`blocks_motion_in_heightmap_no_leaves` (Heightmap.Types en vanilla 26.3). Un estado
con fluido (agua, lava, anegado, algas...) también cuenta para MOTION_BLOCKING, como
`!state.getFluidState().isEmpty()`.
"""

import json
import os
import sys

# Bloques cuyo estado de fluido nunca está vacío aunque no tengan `waterlogged`.
ALWAYS_FLUID = {
    "minecraft:water",
    "minecraft:lava",
    "minecraft:bubble_column",
    "minecraft:kelp",
    "minecraft:kelp_plant",
    "minecraft:seagrass",
    "minecraft:tall_seagrass",
}
AIR = {"minecraft:air", "minecraft:cave_air", "minecraft:void_air"}


def load_tag(root, name, seen=None):
    seen = seen if seen is not None else set()
    if name in seen:
        return set()
    seen.add(name)
    path = os.path.join(root, "tags", "block", name.split(":", 1)[-1] + ".json")
    with open(path, encoding="utf-8") as handle:
        data = json.load(handle)
    out = set()
    for value in data["values"]:
        if isinstance(value, dict):
            value = value["id"]
        if value.startswith("#"):
            out |= load_tag(root, value[1:], seen)
        else:
            out.add(value)
    return out


def ranges(ids):
    ids = sorted(ids)
    out = []
    for state in ids:
        if out and out[-1][1] + 1 == state:
            out[-1][1] = state
        else:
            out.append([state, state])
    return out


def main():
    root = sys.argv[1]
    with open(os.path.join(root, "blocks.json"), encoding="utf-8") as handle:
        blocks = json.load(handle)
    motion = load_tag(root, "minecraft:blocks_motion_in_heightmap")
    no_leaves = load_tag(root, "minecraft:blocks_motion_in_heightmap_no_leaves")
    blocking, blocking_no_leaves, solid = set(), set(), set()
    for name, entry in blocks.items():
        for state in entry["states"]:
            sid = state["id"]
            props = state.get("properties", {})
            fluid = name in ALWAYS_FLUID or props.get("waterlogged") == "true"
            if name in motion or fluid:
                blocking.add(sid)
            if name in no_leaves or fluid:
                blocking_no_leaves.add(sid)
            if name in motion:
                solid.add(sid)
    print("//! Generado por `tools/gen_motion_states.py`: no editar a mano.")
    print("//! Rangos `(primero, último)` de estados de bloque, ordenados.")
    print()
    for label, ids in (
        ("MOTION_BLOCKING", blocking),
        ("MOTION_BLOCKING_NO_LEAVES", blocking_no_leaves),
        ("BLOCKS_MOTION", solid),
    ):
        spans = ranges(ids)
        print("#[rustfmt::skip]")
        print(f"pub const {label}: &[(u16, u16)] = &[")
        for start, end in spans:
            print(f"    ({start}, {end}),")
        print("];")
        print()


if __name__ == "__main__":
    main()
