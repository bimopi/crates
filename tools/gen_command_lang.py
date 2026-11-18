"""Genera crates/mc-commands/src/domain/lang.rs a partir de en_us.json.

Uso:
    python -I tools/gen_command_lang.py original/src/assets/minecraft/lang/en_us.json \
        > crates/mc-commands/src/domain/lang.rs

Solo entran las claves que usan los comandos, el chat y las desconexiones: la consola
y RCON muestran texto plano y el servidor de vanilla también las resuelve en inglés.
"""
import json
import sys

PREFIXES = (
    "commands.", "command.", "argument.", "arguments.", "parsing.", "multiplayer.",
    "gameMode.", "chat.type.", "permissions.", "options.difficulty.", "disconnect.",
    "selectWorld.gameMode.", "team.", "death.attack.generic", "death.attack.outOfWorld",
    "clear.failed.", "chat.copy",
)


def rust_string(value):
    out = []
    for ch in value:
        if ch == "\\":
            out.append("\\\\")
        elif ch == '"':
            out.append('\\"')
        elif ch == "\n":
            out.append("\\n")
        elif ord(ch) < 0x20:
            out.append("\\u{%x}" % ord(ch))
        else:
            out.append(ch)
    return '"' + "".join(out) + '"'


def main():
    with open(sys.argv[1], encoding="utf-8") as handle:
        lang = json.load(handle)
    keys = sorted(key for key in lang if key.startswith(PREFIXES))
    lines = [
        "// Generado por tools/gen_command_lang.py a partir de en_us.json. No editar a mano.",
        "//! Textos en inglés de las claves de comandos, chat y desconexión.",
        "",
        "/// Pares (clave, texto), ordenados por clave para buscar por bisección.",
        "static ENTRIES: [(&str, &str); %d] = [" % len(keys),
    ]
    for key in keys:
        lines.append("    (%s, %s)," % (rust_string(key), rust_string(lang[key])))
    lines += [
        "];",
        "",
        "/// El texto en inglés de una clave, si es de las que se incluyen.",
        "pub fn lookup(key: &str) -> Option<&'static str> {",
        "    ENTRIES",
        "        .binary_search_by(|(candidate, _)| candidate.cmp(&key))",
        "        .ok()",
        "        .map(|index| ENTRIES[index].1)",
        "}",
    ]
    sys.stdout.buffer.write(("\n".join(lines) + "\n").encode("utf-8"))


main()
