# Cómo continuar el port

Guía para quien retome el proyecto. Explica qué se añadió en la rama `feat/loot-tables`, cómo está montado y cuál es el método para seguir portando sistemas desde `original/` sin romper la arquitectura. El estado general del juego sigue en [ROADMAP.md](ROADMAP.md).

## Qué se hizo en esta entrega

### 1. Registro de objetos de 26.3 (`mc-registry`)

- `crates/mc-registry/src/domain/item_names.rs`: los 1658 objetos de 26.3, indexados por su id de protocolo (el número que viaja en los paquetes).
- `crates/mc-registry/src/domain/item_registry.rs`: `item_name(id)` y `item_id("minecraft:diamond")`.
- Se **genera** con `tools/gen_item_registry.py` a partir de `Items.java`, `BlockItemIds.java` e `ItemIds.java`. El orden de registro es el id: un campo `Item` suma uno, una `ColorCollection<Item>` suma 16 (orden de `DyeColor`) y una `WeatheringCopperCollection<Item>` suma 8 (sin cera y con cera; de nuevo a oxidado).
- Validado contra las tablas que ya existían: los ids de herramientas (`1027` = pico de madera, `1052` = pico de diamante, `1255` = tijeras) y 1127 parejas objeto→bloque de `item_states.rs`. Las 14 diferencias son legítimas (semillas→cultivo, `redstone`→`redstone_wire`...).

Para regenerarlo cuando cambie la versión:

```bash
python -I tools/gen_item_registry.py original/src > crates/mc-registry/src/domain/item_names.rs
```

### 2. Tablas de botín de vanilla (crate nuevo `mc-loot`)

Port de `net.minecraft.world.level.storage.loot`. Sustituye la regla "un bloque suelta un objeto de sí mismo" por las tablas reales del data pack: la piedra da adoquín, las menas dan su material (con fortuna), la grava da pedernal a veces, las hojas dan retoños, palos y manzanas, el trigo maduro da trigo y semillas, la losa doble da dos, la hierba alta comprueba su otra mitad, etc.

```
crates/mc-loot/src/
├── domain/        tablas, grupos, entradas, condiciones, modificadores, números (sin E/S)
├── ports/         LootRandom (aleatoriedad) y WorldView (bloques vecinos)
├── application/   LootTables::roll: el recorrido de LootTable/LootPool/entradas de vanilla
└── adapters/      data_pack.rs (carga JSON) y java_random.rs (java.util.Random exacto)
```

Lo que está portado y se comporta como vanilla (mismo orden de consumo de aleatoriedad):

| Pieza | Tipos |
|---|---|
| Entradas | `item`, `empty`, `tag` (con y sin `expand`), `loot_table` (por id o en línea), `dynamic`, `alternatives`, `group`, `sequence`, pesos y calidad |
| Condiciones | `all_of`, `any_of`, `inverted`, `survives_explosion`, `table_bonus`, `random_chance`, `match_tool` (objetos, tags y encantamientos), `match_block`, `location_check` (bloque vecino), `entity_properties` vacío, predicados por referencia (`minecraft:tool/can_silk_touch`) |
| Modificadores | `set_count`, `apply_bonus` (`ore_drops`, `uniform_bonus_count`, `binomial_with_bonus_count`), `explosion_decay`, `limit_count` |
| Números | constante, `uniform`, `binomial` |
| Formato | 26.3 (`condition`/`modifier`) y el anterior (`conditions`/`functions`, `block_state_property`) |

Las **1450 tablas** del data pack (bloques, entidades, cofres, pesca...) cargan sin errores. Para ver qué tipos quedan sin portar:

```bash
cargo run -p mc-loot --example loot_report -- original/src/data/minecraft
```

En las tablas de **bloques** solo faltan `copy_components` y `copy_state`, que no cambian ni el objeto ni la cantidad (copian datos a componentes, y el servidor todavía representa un objeto como id + cantidad). Lo que falta afecta sobre todo a entidades y cofres: `killed_by_player`, `entity_properties` con predicado, `enchanted_count_increase` (botín), `enchant_randomly`, `set_potion`, `set_damage`...

Una condición sin portar **nunca se cumple** (se prefiere no soltar un objeto a inventarlo) y queda registrada en el informe de carga.

### 3. Conexión con el juego (sin acoplar la red al botín)

- Puerto nuevo `mc-network/src/ports/block_drops.rs`: `BlockDrops::drops(&BlockBreak) -> Option<Vec<ItemStack>>`. La sesión y el tick solo conocen este trait.
- Adaptador `mc-server/src/loot_drops.rs` (`LootBlockDrops`): traduce estado → bloque y propiedades con `blocks.json`, objeto de la mano → nombre con `mc-registry`, y las pilas de vuelta a ids. Las variantes de pared (`wall_torch`, `oak_wall_sign`, `*_wall_banner`...) usan la tabla del bloque de pie, como `overrideLootTable` en vanilla.
- `mc-server/src/main.rs` carga las tablas al arrancar y las pasa a cada sesión (`Session::with_block_drops`) y al tick (`world_tick::step_primed_with_drops`). Si el data pack no trae tablas, el servidor arranca igual con la regla anterior.
- Romper a mano (supervivencia): igual que `ServerPlayerGameMode.destroyBlock`. Sin la herramienta correcta no hay botín ni cansancio; con ella manda la tabla.
- **Explosiones de TNT**: los bloques destruidos ahora sueltan botín (antes no soltaban nada). Cada objeto sobrevive con probabilidad 1/radio (`explosion_decay` y `survives_explosion`), y el botín igual se junta en pilas de hasta 16 (`ServerExplosion.addOrAppendStack`), así una explosión grande no llena el suelo de entidades.

### Mejoras sobre vanilla en esta parte

- Un ciclo de tablas que se llaman entre sí se corta a profundidad 32 en vez de desbordar la pila (vanilla solo lo detecta al validar el data pack; un data pack de usuario mal hecho podría tumbar el servidor).
- `uniform_bonus_count` con multiplicador 0 no lanza: Java haría `nextInt(0)` y fallaría.
- Una tabla que no se puede leer se ignora con un mensaje y el resto carga; el servidor no se cae por un JSON roto.

## Cómo se prueba

```bash
cargo test --workspace
cargo test -p mc-loot                      # motor + 1450 tablas reales
cargo test -p mc-server loot_drops         # el adaptador con blocks.json real
```

`crates/mc-loot/tests/vanilla_tables.rs` comprueba casos de vanilla con el data pack real: diamante y toque de seda, la media de 2,2 diamantes con fortuna III, trigo maduro/verde, losa doble, hojas con tijeras y retoños al 5 %, adoquín que sobrevive 1/4 a una explosión de radio 4 y el helecho grande que mira su otra mitad. Si `original/` no está, estos tests se saltan.

`JavaRandom` reproduce `java.util.Random` bit a bit (verificado con un JDK). Ojo: dos semillas consecutivas dan un primer `nextFloat` casi igual; en estadísticas mezcla la semilla o reutiliza el mismo generador (el servidor usa uno solo, compartido).

## Siguientes pasos recomendados (en orden)

1. **Componentes de objeto.** Es lo que más desbloquea: con encantamientos en `ItemStack`, el toque de seda y la fortuna ya funcionan solos (el motor y las condiciones están; hoy la herramienta siempre llega sin encantamientos). Después: `copy_components`, `copy_state`, `set_damage`, `set_potion`.
2. **Durabilidad de herramientas.** Al romper un bloque se gasta 1 (2 para espadas). Usar el registro de objetos para saber la durabilidad máxima.
3. **Botín de criaturas.** Las vacas, cerdos, ovejas y gallinas ya existen; falta matarlas. Al morir, tirar `minecraft:entities/<tipo>` con `has_entity` y portar `killed_by_player` y `enchanted_count_increase`.
4. **Máximo de pila por objeto.** `mc-loot` parte a 64; huevos, perlas o carteles son de 16 y las herramientas de 1. Generarlo de `Items.java` igual que los nombres.
5. **Mudar `block_breaking`, `block_items` e `item_states` a `mc-registry`** usando `item_registry`, para que `mc-network` deje de tener tablas de ids sueltas (fase 8 del ROADMAP).
6. **Cofres y entidades de bloque**: con `mc-loot` ya está la mitad del botín de cofres de estructuras (`chests/*`), falta la generación de estructuras.

## Método para portar un sistema desde `original/`

1. Localiza el paquete Java (`original/src/net/minecraft/...`) y los datos que usa (`original/src/data/minecraft/...`).
2. Decide el crate: si es un contexto nuevo con datos propios, un crate nuevo pequeño (como `mc-loot`); si no, el que corresponda según el README.
3. `domain/`: tipos puros y la lógica que no toca E/S, con tests unitarios. Copia las fórmulas del Java (y cita la clase en un comentario).
4. `ports/`: traits de lo que necesita de fuera (aleatoriedad, mundo, disco).
5. `application/`: el caso de uso que combina dominio y puertos.
6. `adapters/`: la carga de datos (JSON del data pack) y las implementaciones de los puertos.
7. Para enchufarlo al juego: define un puerto en `mc-network/src/ports/` con lo mínimo que la sesión necesita, implementa el adaptador en `mc-server` y conéctalo en `main.rs`. Así `mc-network` no depende del crate nuevo.
8. Si corriges un bug de vanilla, déjalo comentado en el código y apuntado en este archivo o en el ROADMAP.
9. Tests contra el data pack real en `tests/` (que se salten si falta `original/`), y `cargo test --workspace` antes de abrir la PR.

## Entorno de este PC

- Toolchain `stable` (GNU) en `~/.cargo/bin`; el README menciona `+1.97.0`, pero `stable` (1.100) compila y pasa todo.
- Los datos del juego se buscan en `MC_DATA_DIR`, `../server/minecraft-26.3/data/minecraft` o `data/minecraft`. Para usar los de este repo:

```powershell
$env:MC_DATA_DIR = "original/src/data/minecraft"; cargo run -p mc-server
```
