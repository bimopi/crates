"""Genera las tablas de traducción de ids de 26.3 (protocolo 777) hacia los clientes
Java antiguos que traduce `mc-protocol-java`.

Fuentes (datos de hechos del juego, no código):
- Volcados completos de ids por versión de ViaVersion/Mappings
  (`mappings/mapping-<versión>.json`: estados de bloque, bloques, objetos, entidades,
  sonidos, menús, atributos, en orden de registro = id de protocolo).
- Las reglas de sustitución de bloques/objetos nuevos al bajar de versión del mismo
  repositorio (`mappings/diff/mapping-<nueva>to<vieja>.json`).
- Las entradas de los registros sincronizados por versión de misode/mcmeta
  (`registries/data.min.json` de la etiqueta `<versión>-summary`).

Uso (desde la raíz del repo, con los JSON descargados en DIR):
    python -I tools/gen_java_protocol_tables.py DIR crates/mc-protocol-java/src/domain/generated

DIR debe tener `mapping-26.3.json`, `mapping-26.2.json`, `mapping-26.1.json`,
`diff-26.3to26.2.json`, `diff-26.2to26.1.json`, `s-26.3.json`, `s-26.2.json` y
`s-26.1.2.json` (los dos últimos, los `data.min.json` de mcmeta).
"""
import json
import sys
from pathlib import Path

# Registros que el servidor 26.3 sincroniza (mismo orden que `data_pack.rs`).
SYNCHRONIZED_26_3 = [
    "worldgen/biome", "chat_type", "trim_pattern", "trim_material", "wolf_variant",
    "wolf_sound_variant", "pig_variant", "pig_sound_variant", "frog_variant", "cat_variant",
    "cat_sound_variant", "cow_sound_variant", "cow_variant", "chicken_sound_variant",
    "chicken_variant", "zombie_nautilus_variant", "painting_variant", "sulfur_cube_archetype",
    "dimension_type", "damage_type", "banner_pattern", "enchantment", "jukebox_song",
    "instrument", "test_environment", "test_instance", "dialog", "world_clock", "timeline",
    "decorated_pot_pattern", "block_transformer", "worldgen/block_state_provider",
]
# Registros que existían antes pero solo se sincronizan desde 26.3 (ViaVersion los
# añade al subir de 26.2 a 26.3).
ONLY_SYNCHRONIZED_SINCE_26_3 = {"decorated_pot_pattern", "block_transformer"}

# (protocolo, versión de mappings, cadena de diffs desde 26.3, resumen de mcmeta)
TARGETS = [
    (776, "26.2", ["26.3to26.2"], "26.2"),
    (775, "26.1", ["26.3to26.2", "26.2to26.1"], "26.1.2"),
]
CHAIN_VERSIONS = {"26.3to26.2": ("26.3", "26.2"), "26.2to26.1": ("26.2", "26.1")}
FALLBACK_BLOCK_STATE = "stone"
FALLBACK_ITEM = "stone"


def parse_state(state):
    if "[" not in state:
        return state, {}
    name, rest = state.split("[", 1)
    props = {}
    for pair in rest.rstrip("]").split(","):
        if pair:
            key, value = pair.split("=", 1)
            props[key] = value
    return name, props


def format_state(name, props):
    if not props:
        return name
    return name + "[" + ",".join(f"{k}={v}" for k, v in props.items()) + "]"


def diff_lookup(state, diff):
    """Regla de sustitución de ViaVersion para un estado que la versión vieja no tiene."""
    if state in diff:
        return diff[state]
    name, props = parse_state(state)
    for key, value in diff.items():
        key_name, key_props = parse_state(key)
        if key_name == name and key_props and all(props.get(k) == v for k, v in key_props.items()):
            return value
    if name in diff:
        value = diff[name]
        if value.endswith("["):
            return format_state(value[:-1], props)
        return value
    return None


def with_materials(name, diff):
    """Regla `materials` de ViaVersion: un material nuevo se ve como otro viejo (poplar -> birch)."""
    for new, old in diff.get("materials", {}).items():
        name = name.replace(new, old)
    return name


def best_state(candidate, by_name, index_old):
    """El estado viejo más parecido: mismo bloque y el máximo de propiedades iguales."""
    if candidate in index_old:
        return index_old[candidate]
    name, props = parse_state(candidate)
    options = by_name.get(name)
    if not options:
        return None
    best, score = options[0], -1
    for option in options:
        _, option_props = parse_state(option)
        matching = sum(1 for k, v in option_props.items() if props.get(k) == v)
        if matching > score:
            best, score = option, matching
    return index_old[best]


def map_block_states(new, old, diff):
    index_old = {s: i for i, s in enumerate(old)}
    by_name = {}
    for s in old:
        by_name.setdefault(parse_state(s)[0], []).append(s)
    out = []
    for state in new:
        if state in index_old:
            out.append(index_old[state])
            continue
        target = None
        rule = diff_lookup(state, diff.get("blockstates", {}))
        if rule is not None:
            target = best_state(rule, by_name, index_old)
        if target is None:
            target = best_state(with_materials(state, diff), by_name, index_old)
        if target is None:
            target = index_old[FALLBACK_BLOCK_STATE]
        out.append(target)
    return out


def map_names(new, old, rules, fallback, materials=None):
    index_old = {s: i for i, s in enumerate(old)}
    out = []
    for name in new:
        if name in index_old:
            out.append(index_old[name])
        elif rules.get(name) in index_old:
            out.append(index_old[rules[name]])
        elif materials is not None and with_materials(name, materials) in index_old:
            out.append(index_old[with_materials(name, materials)])
        elif fallback is not None:
            out.append(index_old[fallback])
        else:
            out.append(-1)
    return out


def compose(first, second):
    return [second[i] if i >= 0 else -1 for i in first]


def runs(table):
    """Tramos (desde, hacia, largo) en los que el id sube de uno en uno a ambos lados."""
    result = []
    i = 0
    while i < len(table):
        start, target = i, table[i]
        i += 1
        if target >= 0:
            while i < len(table) and table[i] == target + (i - start):
                i += 1
        else:
            while i < len(table) and table[i] < 0:
                i += 1
        result.append((start, target, i - start))
    return result


def inverse(table, old_len):
    """Para lo que manda el cliente: id viejo -> primer id nuevo que cae en él."""
    out = [-1] * old_len
    for new_id, old_id in enumerate(table):
        if old_id >= 0 and out[old_id] < 0:
            out[old_id] = new_id
    return out


def exact_inverse(new, old):
    index_new = {s: i for i, s in enumerate(new)}
    return [index_new.get(s, -1) for s in old]


def rust_runs(name, doc, table):
    lines = [f"/// {doc}", f"pub static {name}: IdRuns = IdRuns {{", f"    len: {len(table)},", "    runs: &["]
    row = []
    for start, target, length in runs(table):
        row.append(f"({start}, {target}, {length})")
        if len(row) == 6:
            lines.append("        " + ", ".join(row) + ",")
            row = []
    if row:
        lines.append("        " + ", ".join(row) + ",")
    lines += ["    ],", "};", ""]
    return "\n".join(lines)


def main():
    src, out_dir = Path(sys.argv[1]), Path(sys.argv[2])
    out_dir.mkdir(parents=True, exist_ok=True)
    load = lambda name: json.loads((src / name).read_text(encoding="utf-8"))
    mappings = {v: load(f"mapping-{v}.json") for v in ("26.3", "26.2", "26.1")}
    diffs = {d: load(f"diff-{d}.json") for d in CHAIN_VERSIONS}
    for protocol, version, chain, summary in TARGETS:
        tables = {}
        for kind in ("blockstates", "blocks", "items", "entities", "sounds", "menus", "attributes"):
            composed = None
            for step in chain:
                newer, older = CHAIN_VERSIONS[step]
                new, old = mappings[newer][kind], mappings[older][kind]
                rules = diffs[step].get(kind, {})
                if kind == "blockstates":
                    table = map_block_states(new, old, diffs[step])
                elif kind == "items":
                    table = map_names(new, old, rules, FALLBACK_ITEM, diffs[step])
                else:
                    table = map_names(new, old, rules, None, diffs[step])
                composed = table if composed is None else compose(composed, table)
            tables[kind] = composed
        summary_data = load(f"s-{summary}.json")
        registries = []
        for registry in SYNCHRONIZED_26_3:
            if registry in ONLY_SYNCHRONIZED_SINCE_26_3 or registry not in summary_data:
                continue
            entries = sorted(f"minecraft:{e}" for e in summary_data[registry])
            registries.append((f"minecraft:{registry}", entries))
        target_items = mappings[version]["items"]
        item_back = exact_inverse(mappings["26.3"]["items"], target_items)
        state_back = inverse(tables["blockstates"], len(mappings[version]["blockstates"]))
        parts = [
            f"//! Tablas generadas por `tools/gen_java_protocol_tables.py` para el protocolo {protocol} ({version}).",
            "//! No editar a mano. Fuentes: ViaVersion/Mappings y misode/mcmeta (ver el script).",
            "",
            "use crate::domain::id_map::IdRuns;",
            "",
            rust_runs("BLOCK_STATES", "Estado de bloque de 26.3 -> estado del cliente.", tables["blockstates"]),
            rust_runs("BLOCKS", "Bloque de 26.3 -> bloque del cliente (-1: no existe).", tables["blocks"]),
            rust_runs("ITEMS", "Objeto de 26.3 -> objeto del cliente.", tables["items"]),
            rust_runs("ENTITIES", "Tipo de entidad de 26.3 -> tipo del cliente (-1: no existe).", tables["entities"]),
            rust_runs("SOUNDS", "Sonido de 26.3 -> sonido del cliente (-1: no existe).", tables["sounds"]),
            rust_runs("MENUS", "Menú de 26.3 -> menú del cliente (-1: no existe).", tables["menus"]),
            rust_runs("ATTRIBUTES", "Atributo de 26.3 -> atributo del cliente (-1: no existe).", tables["attributes"]),
            rust_runs("ITEMS_FROM_CLIENT", "Objeto del cliente -> objeto de 26.3.", item_back),
            rust_runs("BLOCK_STATES_FROM_CLIENT", "Estado del cliente -> estado de 26.3.", state_back),
            f"/// Estados de bloque del cliente: fija los bits de la paleta global.",
            f"pub const BLOCK_STATE_COUNT: usize = {len(mappings[version]['blockstates'])};",
            "",
            "/// Registros sincronizados que el cliente conoce, con sus entradas ordenadas.",
            "pub static REGISTRIES: &[(&str, &[&str])] = &[",
        ]
        for key, entries in registries:
            parts.append(f"    (\"{key}\", &[")
            for entry in entries:
                parts.append(f"        \"{entry}\",")
            parts.append("    ]),")
        parts.append("];")
        parts.append("")
        (out_dir / f"v{protocol}.rs").write_text("\n".join(parts), encoding="utf-8", newline="\r\n")
        changed = sum(1 for i, t in enumerate(tables["blockstates"]) if i != t)
        print(f"{protocol}: {len(runs(tables['blockstates']))} tramos de estados, {changed} estados movidos", file=sys.stderr)


if __name__ == "__main__":
    main()
