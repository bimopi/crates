# Cómo continuar el port

Guía para quien retome el proyecto: cómo está montado después de juntar las ramas del roadmap (`integracion/roadmap`), qué decisiones de integración hay que conocer, cómo se prueba y se mide, y el método para seguir portando sistemas desde `original/`. El estado por sistemas está en [ROADMAP.md](ROADMAP.md); el detalle de cada ronda, en `docs/rondas/`:

| Ronda | Archivo |
|---|---|
| Rendimiento de la generación (árbol compilado, grupo de hilos) | [rendimiento-generacion.md](docs/rondas/rendimiento-generacion.md) |
| Fase 2: ticks, fuego, redstone | [fase-2.md](docs/rondas/fase-2.md) |
| Fase 3: combate y criaturas | [fase-3.md](docs/rondas/fase-3.md) |
| Fases 4 y 5: generador, regiones, dimensiones | [fases-4-5.md](docs/rondas/fases-4-5.md) |
| Fase 6: progresión | [fase-6.md](docs/rondas/fase-6.md) |
| Fases 7 y 9: comandos, multijugador, operación | [fases-7-9.md](docs/rondas/fases-7-9.md) |
| Fases 8 y 10: traductor Java y puerta Bedrock | [fases-8-10.md](docs/rondas/fases-8-10.md) |
| Traducción Bedrock (entrar, terreno, inventario, criaturas) | [traduccion-bedrock.md](docs/rondas/traduccion-bedrock.md) |
| Botín de vanilla y auditoría (la ronda anterior) | [botin-y-auditoria.md](docs/rondas/botin-y-auditoria.md) |

## Primer arranque

```powershell
$env:MC_DATA_DIR = "original/src/data/minecraft"; cargo run --release -p mc-server
```

En la consola del servidor: `op <tu nombre>`. Sin eso no funcionan `/gamemode`, `/tp`, `/give`... (nivel 2). Pon `server-ip=127.0.0.1` en `server.properties` para no escuchar en todas las interfaces mientras pruebas.

## Cómo está montado

- `mc-network` sigue teniendo el juego. La sesión (`application/session/`) está partida por tema con `include!`: cada archivo es otro `impl Session` (combate en `combat.rs`, contenedores en `containers.rs`, progreso en `progression.rs`, multijugador en `multiplayer.rs`, viajes en `travel.rs`, decoración en `decoration.rs`, reacciones del mundo en `world_reactions.rs`...). El mundo (`domain/world_state/`) sigue el mismo corte.
- `mc-server/src/main.rs` monta todo: las tres dimensiones (`Dimensions`, un `WorldState` y un `LocalChat` por dimensión), el `ServerHub` (permisos, órdenes, ganchos), `Gameplay` (recetas, encantamientos, logros, entidades de bloque), el botín, el tic por dimensión, el guardado, la consola, RCON, Query, el traductor Java y la puerta Bedrock. El hub, las dimensiones y `Gameplay` viven lo que el proceso (`Box::leak`): los usan el guardado de `/save-all` y los ganchos desde cualquier hilo.
- Crates: `mc-commands` (Brigadier), `mc-registry` (objetos y sus propiedades), `mc-progress` (logros, estadísticas, libro de recetas), `mc-loot` (botín), `mc-protocol-java` (traductor Java), `mc-bedrock` (RakNet, NetherNet y la traducción a la sesión). `mc-world` y `mc-shared` siguen casi vacíos.

## Decisiones de la integración

Lo que no está en las notas de cada rama porque salió al juntarlas.

- **Generación**: se quedó el programa compilado de `perf/worldgen-rapida`. Los acuíferos de la fase 4 evalúan sus seis funciones con ese mismo programa (`AquiferEval`, `CompiledAquifer` en `vanilla_chunk.rs`) y la densidad de cada bloque se guarda al rellenar la piedra; el intérprete de árbol (`VanillaWorldgen::eval`) no es seguro entre hilos y solo lo usan las pruebas y el generador del Nether/End (cada uno con su copia). El grupo de hilos es uno por datos, semilla y dimensión (`worldgen_pool::pool_for`), con `DimensionGen` por hilo. `Session::generators` y `return_generators` se borraron.
- **Hilos**: generación y decoración usan un hilo por núcleo menos uno (`worldgen_pool::server_threads`), para dejarle un núcleo al tic.
- **Decoración en paralelo** (`world_state/decoration.rs`): los centros se reparten en nueve clases por `(x mod 3, z mod 3)`; dentro de una clase las regiones de 3×3 no se tocan y se decoran a la vez. Mismo resultado que decorarlos de uno en uno en ese orden, con cualquier número de hilos. Sigue con el mundo bloqueado.
- **Difusión entre dimensiones**: los ids de conexión de `LocalChat` son únicos en el proceso, así que un `send_to` se puede repartir entre los tres difusores. `AllDimensions` es un difusor que llega a todos (consola y RCON); `commands::world_scoped` decide qué va solo a la dimensión del mundo (bloques, luz, entidades) y qué a todos (chat, lista, marcadores, títulos, hora). Al viajar, la sesión apunta su id nuevo en el hub (`ServerHub::set_subscription`).
- **Un solo `ItemStack`**: el de la fase 6 (parche de componentes internado, `Copy`). Para la fase 3: `damage()`/`with_damage()`/`damaged_by()`/`max_damage()`, `potion()`/`with_potion()` (id de registro de `Potions.java`) y los alias `stacks_with`/`max_stack`. Un literal `ItemStack { count, item_id }` ya no compila: usa `ItemStack::new(id, cantidad)` o `ItemStack { count, ..pila }`.
- **Una sola experiencia**: `domain::experience::Experience` (con `add_levels`/`spend_levels`). La del jugador vive en `phase6.extras.experience` y se guarda con su progreso; los orbes, la muerte, el yunque, el horno y `/xp` la usan. Hay un único `send_experience`, que además apunta nivel y puntos en el hub para `/xp query`.
- **Ganchos de comandos** (`application/game_hooks.rs`): el gancho valida lo que sabe sin la sesión y manda una `PlayerOrder` (`EffectGive`, `EffectClear`, `Experience`, `Enchant`); la sesión la aplica en su bucle. No uses órdenes con respuesta síncrona desde un gancho: si el objetivo es quien ejecuta el comando, su sesión está ocupada ejecutándolo.
- **Entidades de bloque en las tres dimensiones**: la clave de `BlockEntities` es `(Dimension, BlockCoord)`. `block-entities.txt` solo escribe `dim=` fuera del overworld, así un archivo antiguo se lee igual. El tic, la exportación Anvil y la importación van por dimensión; una tolva no cruza de mundo.
- **Dispensadores**: la fase 2 los arma y apunta el disparo (`BlockSimulation::dispensed`); el tic de entidades de bloque (`block_entity_tick::dispense`) saca el objeto. Para los comportamientos especiales, mira `DispenserBlock.getDispenseMethod`.
- **Protección del spawn**: como vanilla (no actúa sin operadores ni sobre operadores); ya no hace de operador el creativo.

## Cómo se prueba y se mide

```bash
cargo build --workspace --release
cargo test --workspace                      # ~650 pruebas; las del data pack se saltan sin original/
cargo clippy --workspace --all-targets      # sin avisos
cargo test -p mc-network --lib decoration_tests -- --ignored   # decoración real y determinista
```

Pruebas ignoradas contra un servidor en marcha: `join_e2e` y `egg_e2e` (puerto 25565; el jugador de `egg_e2e` tiene que ser operador) y `containers_e2e` (`MC_TEST_PORT`). Hoy el modo por defecto es supervivencia: pon `gamemode=creative` y borra `players.txt` antes de lanzarlas. Comprobado en esta integración contra el binario en `127.0.0.1`: arranque, consola (`op`, `list`, `time`, `effect`, `save-all`, `stop`), entrada completa, paquetes de la fase 6 al entrar y fabricar en la rejilla 2×2; la parte del cofre de `containers_e2e` falla porque el origen cae encima de un árbol (ver el ROADMAP).

Rendimiento (en `--release`; el perfil tiene `lto = "fat"`):

```bash
MC_DATA_DIR=original/src/data/minecraft cargo run --release -p mc-network --example worldgen_bench -- 10 16
cargo run --release -p mc-network --example join_bench -- original/src/data/minecraft 10
```

Referencias: `worldgen_bench` da el hash total `7c41f7edf83eae47` con cualquier número de hilos y `join_bench` el de los bloques decorados `db8eac2c37baf361`. Cifras de este equipo en el ROADMAP (unos 15 ms/chunk con un hilo, ~2 ms/chunk de pared con 16; entrada de 441 chunks: ~0,8 s de generar y ~0,6 s de decorar).

## Siguientes pasos recomendados

1. **Cofres en Bedrock.** El móvil ya entra, camina, rompe, coloca, ve el inventario, la vida y las criaturas, y el golpe llega a la sesión. Falta abrir un cofre. El detalle está en [docs/rondas/traduccion-bedrock.md](docs/rondas/traduccion-bedrock.md). No rehagas la puerta. Ningún teléfono se ha probado en esta pasada.
2. **Traductor Java**: el chat de jugador y el árbol de comandos se descartan para 26.2/26.1; son los primeros que hay que traducir (formato casi igual, cambian ids de registro).
3. **Nether y End compilados**: pasar `NoiseDimensionGen` al `DensityProgram` del overworld (hoy usa el intérprete por bloque; las islas del End necesitan un nodo propio en el compilador).
4. **Encantamientos en combate** (Filo, Protección, Irrompibilidad) ahora que la pila los lleva.
5. **Fase 8**: mudar mundo y ticks a `mc-world`, pruebas de sesión con un transporte de memoria.
6. **Entidades de bloque por dimensión** y **guardar los ticks programados**: son los dos huecos de guardado que más se notan.

## Método para portar un sistema desde `original/`

1. Localiza el paquete Java (`original/src/net/minecraft/...`) y los datos que usa (`original/src/data/minecraft/...`).
2. Decide el crate: si es un contexto nuevo con datos propios, un crate nuevo pequeño (como `mc-loot`); si no, el que corresponda según el README.
3. `domain/`: tipos puros y la lógica que no toca E/S, con tests unitarios. Copia las fórmulas del Java (y cita la clase en un comentario).
4. `ports/`: traits de lo que necesita de fuera (aleatoriedad, mundo, disco).
5. `application/`: el caso de uso que combina dominio y puertos.
6. `adapters/`: la carga de datos (JSON del data pack) y las implementaciones de los puertos.
7. Para enchufarlo al juego: define un puerto en `mc-network/src/ports/` con lo mínimo que la sesión necesita, implementa el adaptador en `mc-server` y conéctalo en `main.rs`. Si es algo que dispara un comando, implementa un gancho (`CommandHooks`) en vez de tocar `commands/`.
8. Si el sistema tiene estado por dimensión, ponlo en `WorldState` (cada dimensión tiene el suyo) y no en algo global.
9. Si corriges un bug de vanilla, déjalo comentado en el código y apuntado en el ROADMAP.
10. Tests contra el data pack real (que se salten si falta `original/`), `cargo test --workspace` y `cargo clippy --workspace --all-targets` antes de abrir la PR. Si tocas la generación, compara los hashes de los dos benchmarks.

## Entorno de este PC

- Toolchain `stable` (GNU) en `~/.cargo/bin` (`export PATH="$HOME/.cargo/bin:$PATH"` en Git Bash).
- Los datos del juego se buscan en `MC_DATA_DIR` y, si no, desde el directorio de trabajo y la carpeta del ejecutable hacia arriba: `server/minecraft-<versión>/data/minecraft`, `original/src/data/minecraft`, `data/minecraft`.
- Otros procesos de este equipo cambian los tiempos de los benchmarks hasta 3×: mide varias veces y quédate con el mínimo.
- Pendiente de decidir desde `c599bdc1`: `work/*` son submódulos sin `.gitmodules` y `telemetri.tl.txt` es un registro de una partida con la ruta del usuario.
