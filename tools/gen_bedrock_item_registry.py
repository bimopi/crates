"""Genera el cuerpo de ItemRegistry (2225) con las entradas vanilla de 1.26.60.

Fuente: PrismarineJS/minecraft-data, data/bedrock/1.26.60/items.json
commit b43925ca90babfd63745de4bbcd84feb35c1b40c. El servidor no descarga datos.
Uso: python tools/gen_bedrock_item_registry.py items.json
"""

import argparse
import json
from pathlib import Path
from struct import pack


TAGS = {"end": 0, "byte": 1, "short": 2, "int": 3, "float": 5,
        "string": 8, "list": 9, "compound": 10}
VERSIONS = {"legacy": 0, "data_driven": 1, "none": 2}
OUTPUT = Path(__file__).resolve().parents[1] / "crates/mc-bedrock/src/domain/items_2225.bin"


def unsigned(value):
    if value < 0:
        raise ValueError(f"VarUInt negativo: {value}")
    out = bytearray()
    while value >= 128:
        out.append(128 | (value & 127))
        value >>= 7
    out.append(value)
    return bytes(out)


def signed(value):
    return unsigned((value << 1) ^ (value >> 31))


def string(value):
    text = value.encode("utf-8")
    return unsigned(len(text)) + text


def nbt_payload(kind, value):
    if kind == "byte":
        return pack("<b", value)
    if kind == "short":
        return pack("<h", value)
    if kind == "int":
        return signed(value)
    if kind == "float":
        return pack("<f", value)
    if kind == "string":
        return string(value)
    if kind == "list":
        element = value["type"]
        items = value["value"]
        return bytes([TAGS[element]]) + signed(len(items)) + b"".join(
            nbt_payload(element, item) for item in items
        )
    if kind == "compound":
        return b"".join(
            nbt_tag(key, tag) for key, tag in value.items()
        ) + b"\x00"
    raise ValueError(f"tipo NBT no admitido: {kind}")


def nbt_tag(name, tag):
    kind = tag["type"]
    return bytes([TAGS[kind]]) + string(name) + nbt_payload(kind, tag["value"])


def registry(items):
    if len(items) != 2080 or len({item["id"] for item in items}) != len(items):
        raise ValueError("se esperan 2080 ids distintos del protocolo 2225")
    out = bytearray(unsigned(len(items)))
    for item in items:
        name = item["name"]
        out.extend(string(name if ":" in name else "minecraft:" + name))
        out.extend(pack("<h?", item["id"], item["componentBased"]))
        out.extend(signed(VERSIONS[item["version"]]))
        out.extend(nbt_tag("", item["nbt"]))
    return out


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("items", type=Path)
    args = parser.parse_args()
    payload = registry(json.loads(args.items.read_text(encoding="utf-8")))
    OUTPUT.write_bytes(payload)
    print(f"{OUTPUT}: {len(payload)} bytes")
