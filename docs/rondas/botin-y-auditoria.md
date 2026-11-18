# Ronda: tablas de botín, auditoría y correcciones (antes de las fases 2-10)

Era el `CONTINUAR.md` de `master` (`a3763964`). Se guarda aquí como detalle histórico: varias cosas de "pendiente" ya se hicieron en las rondas siguientes (filtrar por chunk, comprimir una vez, ritmo de chunks, grupo de generadores, componentes, durabilidad, botín de criaturas, pila máxima). El estado vivo está en [ROADMAP.md](../../ROADMAP.md) y [CONTINUAR.md](../../CONTINUAR.md).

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

## Auditoría de rendimiento, memoria y lógica (después de fusionar #2, #3 y #4)

Se revisó todo el código fusionado. Esto quedó **corregido** (con tests):

| Problema | Efecto | Arreglo |
|---|---|---|
| Un cliente colgado (sin FIN o que no lee) nunca se desconectaba | Hilo bloqueado para siempre y su cola de difusión crecía sin límite (fuga de memoria) | `set_write_timeout` + `TCP_NODELAY`; el keepalive del cliente (`0x1C`) se lee y sin respuesta en 30 s se corta; colas por conexión acotadas (`sync_channel` de 4096) y quien se llena se retira |
| El terreno generado (~400 KB por chunk) no se liberaba nunca | Explorar hacía crecer la RAM sin límite | `WorldState::evict_far_terrain`: cada 2 s se libera lo que está a más de 12 chunks de todo jugador, sin ediciones cerca, sin criaturas y con más de 60 s; se regenera igual si alguien vuelve |
| Una celda que volvía a su valor de terreno seguía guardada como edición | El chunk quedaba "editado" para siempre (luz cara), y el archivo del mundo y la caché de luz solo crecían | `set_block_state` la olvida si el terreno está en memoria |
| El reloj marcaba el mundo como cambiado cada tic | `world-overrides.txt` entero se reescribía y sincronizaba cada 2 s, con el mundo bloqueado | La hora ya no marca cambios; el texto se arma con el candado y el disco va después (`world_file::render` + `write_rendered`) |
| Cada bloque cambiado reenviaba la luz de 9 chunks enteros (~300 KB) a cada jugador, y el tick la recalculaba sin caché con el mundo bloqueado | Tirones de tick y mucho trabajo de luz en el cliente (FPS) | `light_dependents`: solo el chunk de la celda y los vecinos si está en su borde (`light::compute` mira un bloque más allá); el tick usa la caché y `prefill_light` en paralelo y manda tras soltar el candado |
| La paleta de un chunk con >256 estados o >8 biomas daba error | El jugador se desconectaba cada vez que se acercaba a esa sección | Paleta global como vanilla (`Strategy`: 16 bits bloques, 7 bits biomas); índice de paleta con `HashMap` en vez de búsqueda lineal |
| El bucle de 20 TPS dormía 50 ms **después** del trabajo | El servidor iba por debajo de 20 TPS con carga | Reloj por fecha límite |
| La supervivencia tiraba el resto de cada intervalo | Hambre, ahogo y vacío iban más lentos que en vanilla | Se consume solo el tiempo de los tics enteros |
| Buscar la propia posición copiaba la lista entera de jugadores, varias veces por paquete | O(N²) con muchos jugadores | `PlayerRegistry::get` y `count` |
| Cada jugador reescribía y sincronizaba `players.txt` cada 2 s aunque no se moviera | E/S constante | Solo se guarda si cambió |
| Un bloque que cae y no cabe dejaba un objeto invisible | Objeto perdido y fuga en la lista de objetos | `FallingEvents::dropped`: se anuncia y se revela |
| La arena que cae al vacío caía para siempre | Paquete de posición a todos cada tic, para siempre | Se retira por debajo de `MIN_Y - 64` |
| La cola de fluidos desbordada perdía su deduplicación | Inundaciones grandes llenaban la cola de duplicados | Solo salen del conjunto las celdas del lote |
| `max-players` se leía pero no se aplicaba, y la lista mostraba 0 jugadores | Configuración sin efecto | Login rechazado con "El servidor está lleno"; la lista muestra los conectados de verdad |
| "salió del juego" al cortar una conexión que nunca entró | Mensaje falso | Solo para quien llegó a entrar |
| Los bloques que caen por falta de soporte (#4) usaban "un objeto por bloque" | Trigo maduro arrancado así sin semillas extra, etc. | Pasan por las tablas de botín (`tick_neighbor_updates_with_drops`) |

**Pendiente** (detectado, no tocado aún; por impacto):

1. **Filtrar paquetes por distancia**: hoy movimiento, criaturas, objetos y luz van a todos los jugadores aunque no tengan cargado ese chunk. Etiquetar cada difusión con su chunk y filtrar en `flush_outgoing` con `loaded_chunks`. Es lo que más carga quita al cliente (FPS) con varios jugadores.
2. **Comprimir una vez por difusión**: cada sesión descomprime y vuelve a comprimir cada paquete difundido (O(N²) de CPU). Comprimir en el difusor y compartir con `Arc<[u8]>`.
3. **Criaturas con movimiento relativo** (`MoveEntityPos`) en vez de posición absoluta cada tic, y agrupar cambios de bloque por sección (`SectionBlocksUpdate`).
4. **Ritmo de envío de chunks**: hoy van los 441 de golpe; usar `ChunkBatchReceived` para no dar tirones al entrar o al teletransportarse.
5. **Un solo grupo de generadores** compartido por el servidor (hoy hasta 8 por conexión).
6. **Luz entre chunks**: `light::compute` solo mira 1 bloque del vecino, así que una antorcha a 2–14 bloques del borde no ilumina el chunk de al lado (costuras de luz). Arreglarlo cuesta más cálculo: hacerlo junto con una luz incremental.
7. Fusión de objetos del suelo O(n²) por tic (agrupar por celda), tope para criaturas persistentes y `BufWriter` en el transporte.

### Compatibilidad de versiones y Bedrock (#2), estado verificado

- `server.properties` tiene `server-version` (hoy solo `26.3`), `server-port`, `max-players`, `enable-java-compatibility` y `enable-bedrock-compatibility`. El archivo se crea al primer arranque.
- El handshake acepta solo el protocolo nativo (777). Los clientes 1.21–26.2 (767–776) reciben un mensaje claro con su versión; los desconocidos también.
- **Aún no hay traductor de versiones ni puerta Bedrock**: los dos interruptores existen, pero activarlos impide arrancar a propósito, con un mensaje, hasta que existan los adaptadores. Es la fase 10 del ROADMAP. Encaja como adaptadores en `mc-network` (un códec por protocolo que traduzca al modelo de 26.3) y, para Bedrock, un listener UDP/RakNet aparte, con su `bedrock-port` en `server.properties`.

## Ronda de correcciones: iluminación, carga, cubos y rutas

| Problema reportado | Causa | Arreglo |
|---|---|---|
| Sombras totalmente negras en muchos bloques | Los chunks sin ediciones (casi todo el mundo) usaban un atajo que solo bajaba la luz del cielo en vertical: bajo un árbol, un saliente o la boca de una cueva quedaba 0. Tampoco alumbraban la lava ni la piedra luminosa naturales. Y el cálculo completo solo miraba 1 bloque del vecino (costuras entre chunks) | Todos los chunks usan la luz completa de vanilla (cielo y bloques, propagada en 6 direcciones) con `LIGHT_PAD = 8` bloques de los vecinos, leyendo columnas del array del terreno (`light::compute_columns`). Se guarda en caché y se rehace al generarse un vecino. 441 chunks: ~0,6 s en paralelo |
| La carga del mundo tardaba muchísimo | (1) Desde la auditoría el terreno se liberaba al minuto de salir, así que volver a entrar regeneraba todo (~10 s). (2) Cada conexión creaba 8 generadores (~2 s) y los tiraba al salir. (3) La sesión generaba los 441 chunks de golpe sin leer paquetes: el jugador se movía y el servidor lo devolvía atrás una y otra vez (las decenas de `[teletransporte]` del registro). (4) El códec de chunks se había vuelto 3 veces más lento | (1) El terreno solo se libera por encima de 2048 chunks, los más lejanos primero, y ocupa la mitad (`u16`). (2) Grupo compartido de generadores entre conexiones. (3) Envío por lotes: el primer lote (lo que pisa el jugador) sale ya y el resto, de lote en lote, entre paquetes del cliente (`stream_chunks`). (4) Paleta con búsqueda lineal para paletas pequeñas |
| La obsidiana "se teletransporta" al usar el cubo en el agua | (1) `UseItem` no confirmaba la secuencia: el cliente predice el cubo y, sin `BlockChangedAck`, se quedaba con bloques fantasma. (2) El rayo del servidor se muestreaba cada 0,02 bloques y podía dar con otra casilla que el cliente, o con una vecina en diagonal. (3) El cubo lleno solo vertía en aire; vanilla también vierte sobre otro fluido (lava en el agua: obsidiana ahí mismo) | (1) Se confirma cada `UseItem`. (2) Rayo exacto casilla a casilla, como `BlockGetter.clip` (`block_ray::trace`). (3) El cubo lleno vierte en aire o sobre fluido |
| Ruta estática de los datos del juego | `env!("CARGO_MANIFEST_DIR")` se fija al compilar: en otro equipo o usuario buscaba la ruta de quien compiló | `game_data_dir_for` busca en tiempo de ejecución: `MC_DATA_DIR`, y si no, desde el directorio de trabajo y la carpeta del ejecutable hacia arriba (`server/minecraft-<v>/data/minecraft`, `original/src/data/minecraft`, `data/minecraft`). Rutas con `join`: vale igual en Windows, macOS y Linux. El servidor imprime al arrancar qué carpeta usa |

Medir la entrada al mundo sin cliente:

```bash
cargo run -p mc-network --example join_bench -- original/src/data/minecraft 10
```

Hoy: generadores ~2 s (solo la primera conexión), generar 441 chunks ~10 s (repartido en lotes mientras se juega), luz y cargas ~0,6 s, codificar ~0,3 s. Lo siguiente para la carga es acelerar el propio generador (la superficie y la densidad por bloque) y guardar el terreno en disco por regiones, para que reiniciar el servidor no obligue a regenerar.

Notas del commit `c599bdc1`: añade `work/*` como submódulos sin `.gitmodules` (quien clone verá carpetas vacías y `git submodule` no sabrá de dónde bajarlas) y `telemetri.tl.txt`, un registro de una partida con la ruta del usuario. Conviene decidir si se quedan en el repo.
