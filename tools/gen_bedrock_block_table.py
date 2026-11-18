"""Genera la tabla de bloques Bedrock 1.26.62 para `mc-bedrock`.

Lee `work/geyser-mappings/blocks.nbt` (MIT, GeyserMC), que trae, indexado por el id de
estado Java de 26.3, la identidad del estado Bedrock equivalente (nombre y propiedades)
cuando difiere del nombre Java, y `original/src/data/minecraft/blocks.json` para el
nombre y las propiedades de cada estado Java.

El runtime id de Bedrock es el ordinal de la paleta canónica de Bedrock
(`canonical_block_states.nbt`, release 1.26.51, protocolo 2193, copia medida en
`work/axolotl-upstream`): el cliente solo entiende esos ids. Cada estado Java sin pareja
en la paleta acaba apuntando al runtime id de piedra por decisión del puente, no aquí,
y el generador informa cuántos son.

Salida:
    crates/mc-bedrock/src/domain/tables/bedrock_blocks.bin  (u32 LE por estado Java)

Uso:
    python -I tools/gen_bedrock_block_table.py
"""

import gzip
import json
import struct
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NBT = ROOT / "work" / "geyser-mappings" / "blocks.nbt"
CANONICAL = (
    ROOT
    / "work"
    / "axolotl-upstream"
    / "crates"
    / "valentine_gen"
    / "protocolgen"
    / "data"
    / "source"
    / "inputs"
    / "1.26.51"
    / "native"
    / "canonical_block_states.nbt"
)
JAVA_BLOCKS = ROOT / "original" / "src" / "data" / "minecraft" / "blocks.json"
OUT = ROOT / "crates" / "mc-bedrock" / "src" / "domain" / "tables" / "bedrock_blocks.bin"


# --- Lector NBT mínimo (solo lo que usa blocks.nbt: compuestos, listas, cadenas, ints) ---

def parse_nbt(data):
    pos = 0

    def u8():
        nonlocal pos
        v = data[pos]
        pos += 1
        return v

    def i16():
        nonlocal pos
        v = struct.unpack_from(">h", data, pos)[0]
        pos += 2
        return v

    def i32():
        nonlocal pos
        v = struct.unpack_from(">i", data, pos)[0]
        pos += 4
        return v

    def string():
        nonlocal pos
        n = struct.unpack_from(">H", data, pos)[0]
        pos += 2
        s = data[pos:pos + n].decode("utf-8", "replace")
        pos += n
        return s

    def payload(tag):
        if tag == 1:
            return u8()
        if tag == 2:
            return i16()
        if tag == 3:
            return i32()
        if tag == 4:
            v = struct.unpack_from(">q", data, pos)[0]
            _advance(8)
            return v
        if tag == 5:
            v = struct.unpack_from(">f", data, pos)[0]
            _advance(4)
            return v
        if tag == 6:
            v = struct.unpack_from(">d", data, pos)[0]
            _advance(8)
            return v
        if tag == 7:
            n = i32()
            blob = data[pos:pos + n]
            _advance(n)
            return list(blob)
        if tag == 8:
            return string()
        if tag == 9:
            et = u8()
            n = i32()
            if et == 10:
                return [compound_body() for _ in range(n)]
            return [payload(et) for _ in range(n)]
        if tag == 10:
            return compound_body()
        if tag == 11:
            return [i32() for _ in range(i32())]
        raise ValueError(f"tag {tag} no soportado en {pos}")

    def _advance(n):
        nonlocal pos
        pos += n
        return True

    def compound_body():
        d = {}
        while True:
            tag = u8()
            if tag == 0:
                break
            name = string()
            d[name] = payload(tag)
        return d

    tag = u8()
    assert tag == 10, "la raíz debe ser un compuesto"
    string()
    return compound_body()


def java_state_names(path):
    """id de estado Java -> (nombre sin namespace, propiedades como dict de cadenas)."""
    blocks = json.loads(path.read_text(encoding="utf-8"))
    by_id = {}
    for name, entry in blocks.items():
        short = name.split(":", 1)[-1]
        for state in entry.get("states", []):
            props = state.get("properties") or {}
            by_id[int(state["id"])] = (short, {k: str(v) for k, v in props.items()})
    return by_id


def canonical(identifier, props):
    items = ",".join(f"{k}={props[k]}" for k in sorted(props))
    return f"{identifier}[{items}]"


def read_canonical_palette(path):
    """Paleta canónica de Bedrock como lista de (nombre sin namespace, propiedades).

    El ordinal de cada estado es su runtime id en red. El archivo es NBT de red: las
    longitudes y los enteros van como varint, y cada raíz no tiene nombre.
    """
    data = path.read_bytes()
    pos = 0

    def uvar():
        nonlocal pos
        result = shift = 0
        while True:
            byte = data[pos]
            pos += 1
            result |= (byte & 0x7F) << shift
            if not byte & 0x80:
                return result
            shift += 7

    def svar():
        value = uvar()
        return (value >> 1) ^ -(value & 1)

    def text():
        nonlocal pos
        size = uvar()
        value = data[pos:pos + size].decode("utf-8")
        pos += size
        return value

    def value(tag):
        nonlocal pos
        if tag == 1:
            pos += 1
            return struct.unpack_from("<b", data, pos - 1)[0]
        if tag in (3, 4):
            return svar()
        if tag == 8:
            return text()
        if tag == 10:
            return compound()
        if tag == 9:
            element = data[pos]
            pos += 1
            return [value(element) for _ in range(uvar())]
        raise ValueError(f"tag {tag} no soportado en {pos}")

    def compound():
        nonlocal pos
        out = {}
        while True:
            tag = data[pos]
            pos += 1
            if tag == 0:
                return out
            name = text()
            out[name] = value(tag)

    palette = []
    while pos < len(data):
        if data[pos] != 10:
            raise ValueError(f"se esperaba un compuesto raíz en {pos}")
        pos += 1
        text()
        entry = compound()
        props = {k.split(":", 1)[-1]: str(v) for k, v in entry["states"].items()}
        palette.append((entry["name"].split(":", 1)[-1], props))
    return palette


def main():
    root = parse_nbt(gzip.decompress(NBT.read_bytes()))
    mappings = root["bedrock_mappings"]
    names = java_state_names(JAVA_BLOCKS)
    if len(mappings) != len(names):
        print(
            f"aviso: blocks.nbt trae {len(mappings)} estados y blocks.json {len(names)}",
            file=sys.stderr,
        )
    palette = read_canonical_palette(CANONICAL)
    ordinal_of = {}
    stored_keys = {}
    for index, (identifier, props) in enumerate(palette):
        ordinal_of.setdefault(canonical(identifier, props), index)
        stored_keys.setdefault(identifier, set()).update(props)
    measured = json.loads(CANONICAL.with_name("block_state_data.json").read_text(encoding="utf-8"))
    wire_ids = [measured[str(i)]["hashedNetworkId"] for i in range(len(palette))]
    stone_ordinal = ordinal_of[canonical("stone", {})]
    stone = wire_ids[stone_ordinal]
    count = max(len(mappings), max(names) + 1)
    table = []
    missing = Counter()
    for java_id in range(count):
        entry = mappings[java_id] if java_id < len(mappings) else {}
        java_name, java_props = names.get(java_id, ("air", {}))
        identifier = entry.get("bedrock_identifier", java_name)
        if entry.get("state"):
            props = {k.split(":", 1)[-1]: str(v) for k, v in entry["state"].items()}
        else:
            props = java_props
        key = canonical(identifier, props)
        runtime = ordinal_of.get(key)
        if runtime is None:
            # La paleta solo guarda las propiedades que el cliente tiene como estado (el
            # resto lo calcula él, p. ej. las conexiones del polvo rojo): se quitan las
            # que no tiene y se busca otra vez.
            kept = stored_keys.get(identifier, set())
            trimmed = canonical(identifier, {k: v for k, v in props.items() if k in kept})
            runtime = ordinal_of.get(trimmed)
        if runtime is None:
            missing[key] += 1
            runtime = stone_ordinal
        table.append(wire_ids[runtime])
    OUT.parent.mkdir(parents=True, exist_ok=True)
    with OUT.open("wb") as handle:
        handle.write(struct.pack("<I", stone))
        for runtime in table:
            handle.write(struct.pack("<I", runtime))
    unmatched = sum(missing.values())
    print(
        f"{len(table)} estados Java -> paleta de {len(palette)} estados Bedrock; "
        f"sin pareja: {unmatched} estados ({len(missing)} identidades); "
        f"piedra = {stone}; escrito en {OUT.relative_to(ROOT)}"
    )
    for key, hits in missing.most_common(15):
        print(f"  sin pareja: {key} ({hits} estados Java)", file=sys.stderr)


if __name__ == "__main__":
    main()
