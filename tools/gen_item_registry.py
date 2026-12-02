"""Genera el registro de objetos de 26.3 (id de protocolo -> nombre).

La tabla generada vive en el crate. Este script no lo usa el servidor. El argumento
es una carpeta con el fuente de referencia, fuera del build.

El id de protocolo es el orden de registro: cada campo `Item` registra uno, cada
`ColorCollection<Item>` registra 16 (orden de DyeColor) y cada
`WeatheringCopperCollection<Item>` registra 8 (sin cera y luego con cera, de
nuevo a oxidado). Los nombres salen de `BlockItemIds` e `ItemIds`.

Uso (desde la raíz del repo):
    python -I tools/gen_item_registry.py <fuente> > crates/mc-registry/src/domain/item_names.rs
"""
import re
import sys
from pathlib import Path

COLORS = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray",
          "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"]
COPPER_PREFIXES = ["", "exposed_", "weathered_", "oxidized_",
                   "waxed_", "waxed_exposed_", "waxed_weathered_", "waxed_oxidized_"]

DECL = re.compile(r"public static final ([A-Za-z<>.]+) ([A-Z0-9_]+)\s*=(.*?);\s*$", re.S | re.M)


def ids_table(path: Path) -> dict:
    text = path.read_text(encoding="utf-8")
    table = {}
    for kind, name, body in DECL.findall(text):
        simple = re.search(r'create\("([a-z0-9_/.]+)"\)', body)
        if kind.startswith("ColorCollection"):
            base = re.search(r'create(?:SimpleColored)?\("([a-z0-9_]+)"\)', body)
            if base:
                table[name] = [f"{c}_{base.group(1)}" for c in COLORS]
        elif kind.startswith("WeatheringCopperCollection"):
            if "COPPER_BLOCK_SPECIAL_NAMES" in body:
                special = ["copper_block", "copper", "copper", "copper"] * 2
                table[name] = [p + s for p, s in zip(COPPER_PREFIXES, special)]
            else:
                base = re.search(r'create(?:SimpleCopper)?\("([a-z0-9_]+)"\)', body)
                if base:
                    table[name] = [p + base.group(1) for p in COPPER_PREFIXES]
        elif simple:
            table[name] = simple.group(1)
    return table


def main(src_root: str) -> None:
    root = Path(src_root) / "net/minecraft"
    block_ids = ids_table(root / "references/BlockItemIds.java")
    item_ids = ids_table(root / "references/ItemIds.java")
    items_java = (root / "world/item/Items.java").read_text(encoding="utf-8")
    names = []
    for kind, field, body in DECL.findall(items_java):
        if kind not in ("Item", "ColorCollection<Item>", "WeatheringCopperCollection<Item>"):
            continue
        ref = re.search(r"\b(BlockItemIds|ItemIds)\.([A-Z0-9_]+)", body)
        resolved = None
        if ref:
            table = block_ids if ref.group(1) == "BlockItemIds" else item_ids
            resolved = table.get(ref.group(2))
        if resolved is None:
            literal = re.search(r'"([a-z0-9_]+)"', body)
            resolved = literal.group(1) if literal else field.lower()
        if kind == "Item":
            if isinstance(resolved, list):
                raise SystemExit(f"{field}: campo simple con colección")
            names.append(resolved)
        else:
            if not isinstance(resolved, list):
                raise SystemExit(f"{field}: colección sin nombres")
            names.extend(resolved)
    out = sys.stdout
    out.write("// Generado por tools/gen_item_registry.py desde Items.java de 26.3. No editar a mano.\n")
    out.write("/// Nombre (sin `minecraft:`) de cada objeto, indexado por su id de protocolo.\n")
    out.write("#[rustfmt::skip]\npub const ITEM_NAMES: &[&str] = &[\n")
    for name in names:
        out.write(f'    "{name}",\n')
    out.write("];\n")


if __name__ == "__main__":
    main(sys.argv[1])
