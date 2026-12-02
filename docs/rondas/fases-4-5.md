# Fases 4 y 5: terreno generado y otras dimensiones

Ronda de la rama `feat/fases-4-5`. Junta tres líneas de trabajo: el generador de vanilla
completo (acuíferos y decoración), el guardado por regiones con las reglas del mundo
(borde, protección del spawn, distancia de simulación) y las dimensiones (Nether, End,
portales, cama y ancla). El estado general sigue en [ROADMAP.md](../../ROADMAP.md).

## Generador

### Mapas de altura en el paquete de chunk

`domain/heightmap.rs`. El paquete `LevelChunkWithLight` lleva ahora los tres mapas que
vanilla manda al cliente (`Heightmap.Types` con uso `CLIENT`): `WORLD_SURFACE` (no aire),
`MOTION_BLOCKING` (tag `blocks_motion_in_heightmap` o con fluido) y
`MOTION_BLOCKING_NO_LEAVES`. Se empaquetan como `SimpleBitStorage` (9 bits, 7 por
`long`, 37 `long`), relativos a la `y` mínima. Antes iba un mapa vacío y el cliente
dibujaba lluvia dentro de las cuevas. La tabla de estados se genera del data pack:

```bash
python -I -X utf8 tools/gen_motion_states.py data/minecraft \
    > crates/mc-network/src/domain/tables/motion_states.rs
```

### Acuíferos

`domain/worldgen/aquifer.rs`, port de `Aquifer.NoiseBasedAquifer` de 26.3 (la versión
con `exclusion` y `surface_level` en el ajuste de ruido). Sustituye al relleno tosco que
inundaba cualquier hueco bajo el mar:

- Celdas de 16×12×16 con un punto al azar (`positionalRandomFactory` de
  `minecraft:aquifer`), los cuatro puntos más cercanos y su `similarity`.
- Nivel de cada punto: el del mar, uno local (`fluid_level_floodedness`,
  `fluid_level_spread`) o ninguno, según la superficie preliminar de 13 columnas
  alrededor; la lava local sale del ruido `lava` bajo y = -10.
- Barreras de piedra entre dos acuíferos (`calculatePressure` con el ruido `barrier`).
  Solo ahí se evalúa la densidad del bloque, así que el coste es pequeño.
- Lava global bajo y = -54; por encima del techo de muestreo, el fluido global.

Corrección de un error de antes: el agua llegaba hasta `sea_level` incluido; en vanilla
(`FluidStatus.at`) llega hasta `sea_level - 1`.

La pizarra profunda, la roca madre y las vetas de cobre y hierro ya salían de las reglas
de material del overworld (`material_rule/overworld.json` las incluye en 26.3); un test
lo comprueba.

### Decoración

`domain/worldgen/`, la etapa `features` de vanilla leída del data pack:

| Archivo | Qué hace |
|---|---|
| `random.rs` | `WorldgenRandom`: bits de Xoroshiro con los algoritmos de `BitRandomSource` (`nextInt(bound)` de `java.util.Random`), `setDecorationSeed`, `setFeatureSeed`, gaussiana de Marsaglia. `LegacyRandom` es el LCG de Java |
| `blocks.rs` | Estados ↔ bloque y propiedades, `setValue`, y los tags de `tags/block` resueltos |
| `region.rs` | Los 3×3 chunks donde se decora el del centro (el radio de escritura de vanilla) y los mapas de altura `*_WG`, `OCEAN_FLOOR`, `MOTION_BLOCKING`... |
| `model.rs` | `IntProvider`, `HeightProvider` y anclas, `BlockPredicate`, `RuleTest`, proveedores de estado y los 17 modificadores de colocación |
| `features.rs` | `FeaturePlacer` y las características: menas (`ore`, `scattered_ore`), bloque simple con plantas dobles, columnas (caña, algas, cactus), los cuatro selectores, `sequence`/`overlay`, lagos, manantiales, discos, rocas del bosque, nieve y hielo, mazmorras y geodas |
| `trees.rs` | Árboles: troncos recto, bifurcado, gigante, jungla gigante, roble oscuro, roble grande y curvado; copas de mancha, abeto, pino, pino gigante, acacia, roble grande, roble oscuro, jungla, arbusto, dispersa y cerezo (simplificada); decoradores de enredaderas, cacao, suelo, hojarasca; la distancia de las hojas al tronco |
| `features_extra.rs` | Enredaderas, árboles caídos, setas gigantes, hongos del Nether, liquen, piedra luminosa, pilares de basalto y los diez pilares de obsidiana del End |
| `template.rs` | Lector NBT mínimo y la característica `template` (el pozo del desierto) con sus giros |
| `library.rs` | Carga de características, características colocadas, proveedores con nombre y clima de los biomas |
| `decorator.rs` | `FeatureSorter.buildFeaturesPerStep` (orden topológico global por paso) y `applyBiomeDecoration` |

El orden es el de vanilla: las características de los biomas posibles de la dimensión
se ordenan una vez; cada chunk siembra `setDecorationSeed(semilla, x, z)` y cada
característica de los biomas de sus 3×3 chunks se coloca con
`setFeatureSeed(semilla, índice, paso)`. La salida es determinista por semilla (test).

Para que ningún árbol del vecino aparezca después de mandar un chunk, la sesión deja los
chunks como el estado `FULL` de vanilla antes de enviarlos
(`session/decoration.rs::prepare_full_chunks`): terreno generado a dos chunks y
decoración hecha a uno. `WorldState::decorate_chunks` escribe en el terreno (no son
ediciones del jugador), rehace las alturas de las columnas, tira la luz guardada y marca
los chunks para guardarlos en su región.

Qué queda sin portar (`cargo run -p mc-network --example decoration_report`): bambú,
parches de vegetación (musgo, arcilla), espeleotemas, corales, icebergs,
hielo azul, magma submarino, fósiles, sculk, raíces de azalea; en el Nether los deltas de
basalto, las columnas escalonadas y las manchas de roca. Una característica sin portar no coloca nada.
Las islas pequeñas del End, la planta de fruta coral y el marco de la puerta de regreso sí se colocan.

Diferencias con vanilla que quedan apuntadas:

- Los ruidos "legacy" (`BIOME_INFO_NOISE` de las flores, `TEMPERATURE_NOISE`, el ruido de
  las geodas y los proveedores de flores por ruido) son un ruido de valor suave
  (`noise.rs`), no el `PerlinSimplexNoise` de vanilla: las cantidades y las mezclas de
  flores se parecen pero no coinciden bloque a bloque.
- El bioma de una posición es el de su celda de 4×4 (el servidor guarda 16 biomas por
  chunk, sin altura): los biomas de cueva no tienen decoración propia todavía.
- `canSurvive`, `isSolid` y `canBeReplaced` se aproximan con tags (`supports_vegetation`,
  `blocks_motion`, `replaceable`...).
- Las entidades de bloque no existen: el generador de las mazmorras, los cofres, la
  colmena y el cristal del End se ponen como bloque (o se omiten) gastando las mismas
  tiradas.
- La decoración de un lote se hace con el mundo bloqueado: unos 8 ms por chunk. Pasarla
  fuera del candado necesita marcar los chunks "en decoración" para que otra sesión no
  los regenere.

Medir (generación, decoración, luz y codificación):

```bash
cargo run --release -p mc-network --example join_bench -- data/minecraft 6
```

## Regiones, borde, protección del spawn y distancia de simulación

- **Chunks por regiones** (`adapters/region_file.rs`, puerto `ports/chunk_store.rs`). Un
  archivo `r.<rx>.<rz>.rgn` por cada 32×32 chunks. La cabecera es como la de Anvil: 1024
  entradas `desplazamiento<<8 | sectores` y sus marcas de tiempo. Los registros van
  alineados a 4096 bytes y comprimidos con zlib (código 2, como vanilla). Cada registro
  lleva versión, banderas (terreno, decorado), las ediciones del jugador (índice y
  estado) y el terreno: 16 biomas y 24 secciones con paleta e índices empaquetados. Las
  ediciones van primero para leerlas al arrancar sin descomprimir los bloques.
- **Una carpeta por dimensión**, como vanilla: `region/`, `DIM-1/region/` y
  `DIM1/region/` junto al archivo del overworld (`adapters/dimension_worlds.rs`).
- **Mejora sobre vanilla: el guardado sobrevive a un corte.** Un chunk se escribe siempre
  en sectores libres, se baja a disco y solo después se cambia su entrada de la cabecera.
  Si el proceso muere a medias queda la versión anterior intacta; vanilla reescribe en el
  sitio. Un registro roto se avisa y el chunk se regenera.
- **Qué se guarda.** El terreno decorado o con escrituras de un vecino se guarda antes
  de soltarse de la memoria; si el disco falla, el chunk no se suelta. Un chunk solo
  generado y nunca tocado se suelta sin guardar (el generador es determinista). Al pedir
  chunks, primero se leen de las regiones. El guardado periódico (cada 2 s) comprime y
  escribe sin el mundo bloqueado; al cerrar se guarda todo lo pendiente.
- **Migración.** `world-overrides.txt` se sigue leyendo en los dos formatos. Si trae
  bloques, se guardan en su región al arrancar y el archivo queda con `@time`,
  `@difficulty` y `@weather`. Las ediciones de las regiones se cargan en memoria al
  arrancar y mandan sobre las del texto.
- **Borde del mundo.** `InitializeBorder` (0x2c) al entrar, con el borde de vanilla
  (centro 0,0, lado 59 999 968, aviso de 5 bloques y 300 s) acotado por `max-world-size`.
  Picar, colocar y los cubos siguen `ServerLevel.mayInteract`: fuera del borde se
  rechaza y el cliente recibe el bloque de vuelta. El cuerpo no cruza el borde hacia
  fuera. Falta el daño fuera del borde y el cambio de tamaño.
- **Protección del spawn.** `spawn-protection` (16 por defecto, 0 la desactiva) cubre el
  cuadrado de Chebyshev alrededor de (0,0), solo en el overworld (la dimensión de
  reaparición, como `isUnderSpawnProtection`). Diferencia con vanilla: vanilla la
  desactiva mientras no haya operadores; aquí aún no hay lista de operadores, así que el
  creativo hace de operador (TODO para la fase 7).
- **Distancia de simulación.** `simulation-distance` (10, acotada a 3..=32) es
  independiente de la vista. Se manda `SetSimulationDistance` (0x71). Fluidos y criaturas
  solo avanzan a esa distancia de algún jugador de la misma dimensión. Falta aplicarlo a
  TNT, bloques que caen, objetos y redstone.

## Dimensiones

- **Tres mundos a la vez** (`application/dimensions.rs`): un `WorldState` y un difusor por
  dimensión. Lo que pasa en el Nether solo llega a quien está en el Nether; el chat y la
  lista de jugadores van a todos. La sesión cambia de mundo al viajar (`travel.rs`).
- **Tipo de dimensión y horario.** El paquete de entrada lista las tres dimensiones;
  `Respawn` lleva la dimensión nueva. La hora y el clima solo avanzan en el overworld; el
  Nether y el End tienen la hora fija de su `dimension_type`.
- **Generación** (`domain/dimensions/noise_gen.rs`): `NoiseBasedChunkGenerator` con
  `noise_settings/nether.json` y `end.json` y sus reglas de superficie. Biomas del Nether
  con su preajuste multi-ruido; el End con `TheEndBiomeSource` y las islas exteriores
  (`end_islands.rs`, el LCG exacto). El cliente del Nether y del End recibe 16 secciones
  (de 0 a 255, `window.rs`). Diferencia con vanilla: esos ajustes piden
  `legacy_random_source` y los ruidos del árbol de densidad se siembran con Xoroshiro,
  así que la forma no coincide bloque a bloque con vanilla para la misma semilla.
- **Decoración en el Nether y el End**: la misma de arriba con los biomas de cada
  dimensión (hongos gigantes, piedra luminosa, pilares de basalto, menas del Nether, los
  pilares de obsidiana del End con su jaula).
- **Portal del Nether** (`nether_portal.rs`): forma del marco de obsidiana
  (`PortalShape`), encendido con mechero o fuego, cruce tras 80 tics en supervivencia (1
  en creativo) con enfriamiento, coordenadas por 8, búsqueda de un portal cercano en el
  destino y, si no hay, creación de uno nuevo con su plataforma (`PortalForcer`).
- **Portal del End** (`end_portal.rs`): los doce marcos con ojo de ender forman el portal;
  al cruzar se llega a la plataforma de obsidiana (100, 49, 0) con el jugador encima, en y = 50,
  (`EndPlatformFeature`); desde el End se vuelve al punto de reaparición.
- **Cama y ancla** (`respawn.rs`): la cama fija el punto de reaparición en el overworld
  (y explota en el Nether y el End), el ancla se carga con piedra luminosa y funciona en
  el Nether; al morir se reaparece junto a ellas (gastando una carga del ancla) o en el
  spawn del mundo si ya no valen. El punto se guarda con el jugador.
