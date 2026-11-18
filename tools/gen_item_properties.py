"""Genera las propiedades fijas de cada objeto de 26.3 (pila máxima, durabilidad,
encantabilidad, casilla de equipo, reparación, resto al fabricar, combustible y
compostaje) a partir de `Items.java`, `ToolMaterial.java`, `ArmorMaterials.java`
y los `context_int_provider` del data pack.

El orden es el mismo que el de `gen_item_registry.py`: la tabla se indexa con el
id de protocolo del objeto.

Uso (desde la raíz del repo):
    python -I tools/gen_item_properties.py original/src > crates/mc-registry/src/domain/item_properties_table.rs
"""
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_item_registry import DECL, ids_table  # noqa: E402

ARMOR_UNITS = {"HELMET": 11, "CHESTPLATE": 16, "LEGGINGS": 15, "BOOTS": 13, "BODY": 16}
ARMOR_SLOTS = {"HELMET": "head", "CHESTPLATE": "chest", "LEGGINGS": "legs", "BOOTS": "feet", "BODY": "body"}
SLOTS = {"HEAD": "head", "CHEST": "chest", "LEGS": "legs", "FEET": "feet", "BODY": "body",
         "OFFHAND": "offhand", "MAINHAND": "mainhand", "SADDLE": "saddle"}
RARITIES = {"COMMON": 0, "UNCOMMON": 1, "RARE": 2, "EPIC": 3}


def camel_to_snake(name: str) -> str:
    return name.lower()


def tool_materials(root: Path) -> dict:
    text = (root / "world/item/ToolMaterial.java").read_text(encoding="utf-8")
    table = {}
    for m in re.finditer(
        r"ToolMaterial ([A-Z_]+) = new ToolMaterial\(\s*BlockTags\.[A-Z_]+,\s*(\d+),\s*[\d.F]+,\s*[\d.F]+,\s*(\d+),\s*ItemTags\.([A-Z_]+)",
        text,
    ):
        table[m.group(1)] = (int(m.group(2)), int(m.group(3)), m.group(4).lower())
    return table


def armor_materials(root: Path) -> dict:
    text = (root / "world/item/equipment/ArmorMaterials.java").read_text(encoding="utf-8")
    table = {}
    for m in re.finditer(
        r"ArmorMaterial ([A-Z_]+) = new ArmorMaterial\(\s*(\d+),\s*makeDefense\([^)]*\),\s*(\d+),.*?ItemTags\.([A-Z_]+)",
        text,
        re.S,
    ):
        table[m.group(1)] = (int(m.group(2)), int(m.group(3)), m.group(4).lower())
    return table


def fuel_times(data: Path) -> dict:
    table = {}
    for path in (data / "context_int_provider/cooking").glob("time_*.json"):
        value = json.loads(path.read_text(encoding="utf-8"))
        if isinstance(value, dict) and isinstance(value.get("left"), int):
            table["COOKING_" + path.stem.upper()] = value["left"]
    return table


def compost_chances(data: Path) -> dict:
    table = {}
    for path in (data / "context_int_provider/compostable").glob("*.json"):
        value = json.loads(path.read_text(encoding="utf-8"))
        chance = 100
        if isinstance(value, dict):
            dist = value.get("default", {}).get("distribution", [])
            total = sum(entry["weight"] for entry in dist)
            hits = sum(entry["weight"] for entry in dist if entry["data"] == 1)
            if total:
                chance = round(100 * hits / total)
        table["COMPOSTABLE_" + path.stem.upper()] = chance
    return table


def item_name_of(field: str, items_java: str) -> str:
    return field.lower()


def properties(body: str, tools: dict, armors: dict, fuels: dict, composts: dict, names: dict) -> dict:
    props = {"stack": 64, "damage": 0, "enchantable": 0, "slot": None, "rarity": 0,
             "repair": None, "remainder": None, "fuel": 0, "compost": 0, "fire": False}
    m = re.search(r"\.(pickaxe|axe|hoe|shovel|sword|spear)\(ToolMaterial\.([A-Z_]+)", body)
    if m and m.group(2) in tools:
        durability, enchant, tag = tools[m.group(2)]
        props.update(stack=1, damage=durability, enchantable=enchant, repair="#minecraft:" + tag)
    m = re.search(r"\.humanoidArmor\(ArmorMaterials\.([A-Z_]+),\s*ArmorType\.([A-Z]+)\)", body)
    if m and m.group(1) in armors:
        multiplier, enchant, tag = armors[m.group(1)]
        props.update(stack=1, damage=ARMOR_UNITS[m.group(2)] * multiplier, enchantable=enchant,
                     slot=ARMOR_SLOTS[m.group(2)], repair="#minecraft:" + tag)
    m = re.search(r"\.wolfArmor\(ArmorMaterials\.([A-Z_]+)\)", body)
    if m and m.group(1) in armors:
        multiplier, _, tag = armors[m.group(1)]
        props.update(stack=1, damage=ARMOR_UNITS["BODY"] * multiplier, slot="body", repair="#minecraft:" + tag)
    if re.search(r"\.(horseArmor|nautilusArmor)\(", body):
        props.update(stack=1, slot="body")
    m = re.search(r"\.durability\((\d+)\)", body)
    if m:
        props.update(stack=1, damage=int(m.group(1)))
    m = re.search(r"\.stacksTo\((\d+)\)", body)
    if m:
        props["stack"] = int(m.group(1))
    m = re.search(r"\.enchantable\((\d+)\)", body)
    if m:
        props["enchantable"] = int(m.group(1))
    m = re.search(r"(?:\.equippable(?:Unswappable)?\(|Equippable\.builder\()EquipmentSlot\.([A-Z]+)", body)
    if m and props["slot"] is None:
        props["slot"] = SLOTS.get(m.group(1))
    m = re.search(r"\.rarity\(Rarity\.([A-Z]+)\)", body)
    if m:
        props["rarity"] = RARITIES[m.group(1)]
    m = re.search(r"\.repairable\((?:ItemTags\.([A-Z_]+)|([A-Z_]+))\)", body)
    if m:
        props["repair"] = "#minecraft:" + m.group(1).lower() if m.group(1) else "minecraft:" + names.get(m.group(2), m.group(2).lower())
    m = re.search(r"\.craftRemainder\(([A-Z_]+)\)", body)
    if m:
        props["remainder"] = "minecraft:" + names.get(m.group(1), m.group(1).lower())
    m = re.search(r"\.cookingFuel\(ContextIntProviders\.([A-Z_]+)\)", body)
    if m:
        props["fuel"] = fuels.get(m.group(1), 0)
    m = re.search(r"\.compostable\(ContextIntProviders\.([A-Z_]+)\)", body)
    if m:
        props["compost"] = composts.get(m.group(1), 0)
    if ".fireResistant()" in body:
        props["fire"] = True
    return props


def opt(value):
    return f'Some("{value}")' if value else "None"


def main(src_root: str) -> None:
    root = Path(src_root) / "net/minecraft"
    data = Path(src_root) / "data/minecraft"
    block_ids = ids_table(root / "references/BlockItemIds.java")
    item_ids = ids_table(root / "references/ItemIds.java")
    items_java = (root / "world/item/Items.java").read_text(encoding="utf-8")
    tools = tool_materials(root)
    armors = armor_materials(root)
    fuels = fuel_times(data)
    composts = compost_chances(data)

    decls = [(k, f, b) for k, f, b in DECL.findall(items_java)
             if k in ("Item", "ColorCollection<Item>", "WeatheringCopperCollection<Item>")]
    # Nombre de cada campo simple, para resolver `craftRemainder(BUCKET)` y `repairable(X)`.
    field_names = {}
    for kind, field, body in decls:
        if kind != "Item":
            continue
        ref = re.search(r"\b(BlockItemIds|ItemIds)\.([A-Z0-9_]+)", body)
        resolved = None
        if ref:
            table = block_ids if ref.group(1) == "BlockItemIds" else item_ids
            resolved = table.get(ref.group(2))
        if isinstance(resolved, str):
            field_names[field] = resolved

    rows = []
    for kind, field, body in decls:
        props = properties(body, tools, armors, fuels, composts, field_names)
        count = 1 if kind == "Item" else (16 if kind.startswith("ColorCollection") else 8)
        rows.extend([props] * count)

    out = sys.stdout
    out.write("// Generado por tools/gen_item_properties.py desde Items.java de 26.3. No editar a mano.\n")
    out.write("use super::item_properties::{EquipSlot, ItemProperties};\n\n")
    out.write("/// Propiedades fijas de cada objeto, indexadas por su id de protocolo.\n")
    out.write("#[rustfmt::skip]\npub const ITEM_PROPERTIES: &[ItemProperties] = &[\n")
    slot_names = {None: "None", "head": "Some(EquipSlot::Head)", "chest": "Some(EquipSlot::Chest)",
                  "legs": "Some(EquipSlot::Legs)", "feet": "Some(EquipSlot::Feet)",
                  "body": "Some(EquipSlot::Body)", "offhand": "Some(EquipSlot::Offhand)",
                  "mainhand": "Some(EquipSlot::Mainhand)", "saddle": "Some(EquipSlot::Saddle)"}
    for p in rows:
        out.write(
            f"    ItemProperties {{ max_stack: {p['stack']}, max_damage: {p['damage']}, "
            f"enchantable: {p['enchantable']}, slot: {slot_names[p['slot']]}, rarity: {p['rarity']}, "
            f"repair: {opt(p['repair'])}, remainder: {opt(p['remainder'])}, fuel: {p['fuel']}, "
            f"compost: {p['compost']}, fire_resistant: {'true' if p['fire'] else 'false'} }},\n"
        )
    out.write("];\n")


if __name__ == "__main__":
    main(sys.argv[1])
