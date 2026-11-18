"""Genera la tabla de bloques de 26.3 para `mc-network` (`domain/tables/block_table.rs`).

Lee `blocks.json` (nombre, propiedades e ids de estado), los tags de bloque del data
pack, la inflamabilidad de `FireBlock.bootStrap`, la reacción a los pistones y la
conductividad de `Blocks.java`, y las entidades de bloque de `BlockEntityTypes.java`.

Uso:
    python -I tools/gen_block_table.py original/src > crates/mc-network/src/domain/tables/block_table.rs
"""

import json
import re
import sys
from pathlib import Path

# Tags que usa el servidor. El nombre de la constante es el del tag en mayúsculas.
TAGS = [
    "logs",
    "leaves",
    "prevents_nearby_leaf_decay",
    "saplings",
    "dirt",
    "supports_bamboo",
    "supports_vegetation",
    "supports_sugar_cane",
    "supports_sugar_cane_adjacently",
    "supports_cactus",
    "maintains_farmland",
    "grows_crops",
    "supports_melon_stem_fruit",
    "supports_pumpkin_stem_fruit",
    "infiniburn_overworld",
    "soul_fire_base_blocks",
    "replaceable_by_trees",
    "replaceable",
    "ice",
    "fire",
    "buttons",
    "stone_buttons",
    "pressure_plates",
    "stone_pressure_plates",
    "doors",
    "trapdoors",
    "fence_gates",
    "mob_interactable_doors",
]

PUSH = {"NORMAL": 0, "POPPED": 1, "IMMOVEABLE": 2, "PUSH_ONLY": 3, "PUSH": 3, "PUSH_PULL": 0}


def load_tag(tags_dir, name, cache, stack=()):
    if name in cache:
        return cache[name]
    path = tags_dir / f"{name}.json"
    values = set()
    if path.exists():
        for value in json.loads(path.read_text(encoding="utf-8"))["values"]:
            if isinstance(value, dict):
                value = value["id"]
            if value.startswith("#"):
                inner = value[1:].removeprefix("minecraft:")
                if inner not in stack:
                    values |= load_tag(tags_dir, inner, cache, stack + (name,))
            else:
                values.add(value.removeprefix("minecraft:"))
    cache[name] = values
    return values


def parse_blocks_java(text, names):
    """Reacción a pistones y conductividad por bloque, leídas del registro."""
    helpers = {}
    for match in re.finditer(
        r"private static BlockBehaviour\.Properties (\w+)\((.*?)\n   }", text, re.S
    ):
        helpers[match.group(1)] = match.group(2)

    def props_of(body):
        push = None
        conductor = None
        found = re.search(r"PushReaction\.([A-Z_]+)", body)
        if found:
            push = found.group(1)
        found = re.search(r"isRedstoneConductor\(Blocks::(never|always)\)", body)
        if found:
            conductor = found.group(1)
        return push, conductor

    statements = {}
    copies = {}
    for match in re.finditer(
        r"public static final Block (\w+) = (.*?);\n", text, re.S
    ):
        field, body = match.group(1), match.group(2)
        ident = re.search(r"Block(?:Item)?Ids\.(\w+)", body)
        name = (ident.group(1) if ident else field).lower()
        push, conductor = props_of(body)
        for helper, helper_body in helpers.items():
            if re.search(rf"\b{helper}\(", body):
                helper_push, helper_conductor = props_of(helper_body)
                push = push or helper_push
                conductor = conductor or helper_conductor
        copied = re.search(r"of(?:Full|Legacy)Copy\((\w+)\)", body)
        if copied:
            copies[name] = copied.group(1).lower()
        statements[name] = [push, conductor]

    for name, source in copies.items():
        if source in statements:
            push, conductor = statements[name]
            statements[name] = [
                push or statements[source][0],
                conductor or statements[source][1],
            ]
    return {name: value for name, value in statements.items() if name in names}


def parse_flammable(text, names):
    table = {}
    for match in re.finditer(r"setFlammable\(Blocks\.(\w+), (\d+), (\d+)\)", text):
        name = match.group(1).lower()
        if name in names:
            table[name] = (int(match.group(2)), int(match.group(3)))
        else:
            print(f"// aviso: bloque inflamable desconocido {name}", file=sys.stderr)
    return table


def parse_block_entities(text, names):
    found = set()
    for match in re.finditer(r"Blocks\.([A-Z0-9_]+)", text):
        name = match.group(1).lower()
        if name in names:
            found.add(name)
        else:
            # Colecciones (`COPPER_CHEST`, `SHULKER_BOXES`...): todos los que lo contienen.
            base = name.removesuffix("es").removesuffix("s") if name.endswith("s") else name
            for candidate in names:
                if base in candidate:
                    found.add(candidate)
    return found


def main():
    root = Path(sys.argv[1])
    data = root / "data" / "minecraft"
    blocks_json = json.loads((data / "blocks.json").read_text(encoding="utf-8"))
    java = root / "net" / "minecraft" / "world" / "level" / "block"

    blocks = []
    for full_name, block in blocks_json.items():
        name = full_name.removeprefix("minecraft:")
        # Los ids recorren las propiedades por orden alfabético (`StateDefinition`).
        properties = sorted(block.get("properties", {}).items())
        states = block["states"]
        first = min(state["id"] for state in states)
        default = next(state["id"] for state in states if state.get("default"))
        # Comprueba el orden de los ids: la última propiedad varía más rápido.
        for state in states:
            index = 0
            for prop, values in properties:
                index = index * len(values) + values.index(state["properties"][prop])
            assert state["id"] == first + index, (name, state)
        count = 1
        for _, values in properties:
            count *= len(values)
        assert count == len(states), name
        blocks.append((first, name, default, properties))
    blocks.sort()
    names = {name for _, name, _, _ in blocks}
    index_of = {name: index for index, (_, name, _, _) in enumerate(blocks)}

    registry = parse_blocks_java((java / "Blocks.java").read_text(encoding="utf-8"), names)
    flammable = parse_flammable((java / "FireBlock.java").read_text(encoding="utf-8"), names)
    entities = parse_block_entities(
        (java / "entity" / "BlockEntityTypes.java").read_text(encoding="utf-8"), names
    )
    tags_dir = data / "tags" / "block"
    cache = {}

    prop_ids = {}
    prop_lines = []

    def prop_const(prop, values):
        key = (prop, tuple(values))
        if key not in prop_ids:
            prop_ids[key] = f"P{len(prop_ids)}"
            joined = ", ".join(f'"{value}"' for value in values)
            prop_lines.append(
                f'const {prop_ids[key]}: Prop = Prop {{ name: "{prop}", values: &[{joined}] }};'
            )
        return prop_ids[key]

    rows = []
    for first, name, default, properties in blocks:
        props = ", ".join(prop_const(prop, values) for prop, values in properties)
        push, conductor = registry.get(name, [None, None])
        push_code = PUSH.get(push or "NORMAL", 0)
        ignite, burn = flammable.get(name, (0, 0))
        flags = 0
        if name in entities:
            flags |= 1
        if conductor == "never":
            flags |= 2
        if conductor == "always":
            flags |= 4
        rows.append(
            f'    BlockDef {{ name: "{name}", first: {first}, default: {default}, '
            f"props: &[{props}], push: {push_code}, ignite: {ignite}, burn: {burn}, flags: {flags} }},"
        )

    out = []
    out.append("//! Bloques de 26.3 (protocolo 777): nombre, primer estado, estado por defecto,")
    out.append("//! propiedades, reacción a pistones, inflamabilidad y tags. Generado por")
    out.append("//! `tools/gen_block_table.py` desde `blocks.json`, los tags y `Blocks.java`.")
    out.append("//! No editar a mano.")
    out.append("")
    out.append("use super::{BlockDef, Prop};")
    out.append("")
    out.extend(prop_lines)
    out.append("")
    out.append(f"pub static BLOCKS: [BlockDef; {len(rows)}] = [")
    out.extend(rows)
    out.append("];")
    out.append("")
    out.append("/// Índices en `BLOCKS` de cada tag, ordenados para la búsqueda binaria.")
    out.append("pub mod tag {")
    for tag in TAGS:
        members = sorted(index_of[name] for name in load_tag(tags_dir, tag, cache) if name in index_of)
        joined = ", ".join(str(member) for member in members)
        out.append(f"    pub static {tag.upper()}: &[u16] = &[{joined}];")
    out.append("}")
    sys.stdout.buffer.write(("\n".join(out) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
