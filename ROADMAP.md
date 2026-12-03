# Roadmap

Servidor de Minecraft en Rust con versión base elegida en `server.properties` (hoy solo 26.3, protocolo 777). El cliente oficial entra, camina, construye, pelea, fabrica, viaja al Nether y al End y ve a otros jugadores. Aquí está el estado por sistemas y lo que falta; el detalle de cada ronda vive en [`docs/rondas/`](docs/rondas/) y cómo seguir trabajando en [CONTINUAR.md](CONTINUAR.md).

La paridad total con el servidor de Mojang son miles de bloques, entidades, recetas y paquetes. Aquí están los sistemas, no cada id. No se reescribe ningún archivo guardado: si un dato nuevo tiene que guardarse, se añade con un formato que siga leyendo los archivos de antes.

## Avisos para quien arranca el servidor

- **Los comandos exigen permisos** (fases 7-9). `/gamemode`, `/tp`, `/time`, `/give`, `/effect`... piden nivel 2. Para probar: `op <nombre>` en la consola del servidor (o por RCON). Las listas van en `ops.json`, `whitelist.json`, `banned-players.json` y `banned-ips.json`, con el formato de vanilla.
- **La protección del spawn** (16 bloques alrededor de 0,0 en el overworld) solo actúa cuando hay algún operador, y no afecta a los operadores, como vanilla.
- **Mundo por regiones** (fases 4-5): los chunks decorados o editados se guardan en `region/`, `DIM-1/region/` y `DIM1/region/`. `world-overrides.txt` se sigue leyendo y se migra solo; desde entonces guarda la hora, la dificultad y el clima.
- **Archivos nuevos**: `world-gamerules.txt` (reglas de juego), `block-entities.txt` (cofres, hornos... de las tres dimensiones; `dim=` solo fuera del overworld), `player-progress/<nombre>.txt` (logros, recetas, estadísticas, experiencia, cofre de ender), `logs/latest.log`. `players.txt` añade campos opcionales (componentes por casilla, dimensión y punto de reaparición) que las versiones anteriores ignoran.
- `server.properties` tiene ya las claves de vanilla (motd, semilla, modo, dificultad, lista blanca, RCON, Query, `simulation-distance`, `max-world-size`, `spawn-protection`...) y `bedrock-port`. Las que falten se añaden al final sin tocar el resto.
- No dejes el servidor escuchando en `0.0.0.0` fuera de una red de confianza: usa `server-ip`. RCON, Query y la puerta Bedrock se abren en esa misma dirección.

## Ya está

### Mundo y generación (fases 4, 5 y rendimiento)

- Generador de vanilla 26.3 para el overworld: densidad compilada (`vanilla_compiled.rs`, bit a bit igual al intérprete de árbol), biomas multi-ruido, reglas de superficie con pizarra profunda, roca madre y vetas, **acuíferos** de vanilla (cuevas secas, lagos subterráneos, barreras, lava bajo y = -54) y **decoración** del data pack (menas, árboles con sus troncos y copas, pasto, flores, lagos, manantiales, geodas, mazmorras, setas gigantes, enredaderas, árboles caídos, pozo del desierto...).
- Un **grupo de hilos de generación** por dimensión para todo el servidor (`application/worldgen_pool.rs`): un hilo por núcleo menos uno (el del tic), cola urgente delante de la de fondo, un chunk pedido por varias sesiones se genera una vez y los anillos de alrededor se adelantan de fondo. La decoración se reparte entre núcleos por clases de 3×3 sin solaparse y es determinista.
- Mapas de altura en el paquete de chunk; chunks por regiones (formato propio tipo Anvil que sobrevive a un corte); borde del mundo; protección del spawn; distancia de simulación independiente de la vista.
- **Nether y End** a la vez que el overworld: generador de ruido con sus ajustes, compilado en el mismo `DensityProgram` (bit a bit igual al intérprete; las islas exteriores del End son un nodo), portales del Nether (marco, encendido, búsqueda y creación en el destino) y del End (marcos con ojo, plataforma), cama y ancla de reaparición. En el End la decoración pone las islas pequeñas, la planta de fruta coral y el marco de la puerta de regreso. Cada dimensión tiene su mundo y su difusor.

### El mundo reacciona (fase 2)

- Ticks programados con prioridad, avisos a vecinos por rondas, tick aleatorio (hierba, micelio, cultivos con `getGrowthSpeed`, tallos, caña, cactus, bambú, retoños, hojas con distancia, hielo, nieve, tierra de cultivo, lava que prende).
- Fuego (`FireBlock` y de almas): propagación, consumo, `infiniburn`, lluvia, TNT.
- Redstone: polvo con conexiones de vanilla, antorcha (con quemado), repetidor, comparador, palanca, botones, placas (también de peso), observador, lámpara, puertas, trampillas, puertas de valla, TNT, pistones normales y pegajosos, y **dispensadores y soltadores** (se arman con la señal y a los 4 tics sueltan un objeto de su inventario).
- Agua y lava, bloques que caen, TNT con daño por exposición, luz completa de vanilla, hora y clima que avanzan y se guardan. TNT, bloques que caen, objetos y ticks de redstone solo avanzan dentro de `simulation-distance`.

### Combate y criaturas (fase 3)

- Golpe con barra de ataque, crítico, barrido, golpe de carrera, empuje; armas y armadura de vanilla con dureza; escudo (y el hacha que lo desactiva); invulnerabilidad; desgaste de armas, herramientas, armadura, escudo y arco. Filo, Castigo, Perdición y Empalar suman daño (Empalar solo contra acuáticos; hoy ninguna criatura lo es). Densidad suma por bloque caído en la maza y Quiebre baja la defensa del otro jugador. Retroceso y Aspecto ígneo empujan y encienden. Filo arrasador sube el barrido. Protección, contra el fuego, contra explosiones, contra proyectiles y Caída de pluma restan según el tipo (tope 20). Irrompibilidad anula puntos de desgaste. Espinas devuelve daño mágico. El arco aplica Poder, Empuje, Llama e Infinidad (no gasta la flecha normal). Eficiencia acelera la herramienta correcta y, bajo el agua y sin suelo, Afinidad acuática quita el castigo de un quinto. Respiración ahorra aire y Protección contra el fuego acorta la quemadura de la lava. Reparación gasta experiencia en la pieza más dañada. Maldición de desaparición no suelta el objeto al morir; la de ligadura ya impide quitarse la armadura. Toque de seda, Fortuna y Saqueo siguen en el botín. Agilidad acuática, Sigilo rápido, Paso de alma, Caminante gélido, Lealtad, Propulsión acuática, Canalización, Atracción, Suerte del mar, Multidisparo, Perforación, Carga rápida, Ráfaga y Estocada tienen la fórmula del data pack y aún no mueven el juego (no hay pesca, disparo de ballesta, lanzamiento de tridente, hielo escarchado ni golpe de maza en el aire). La lentitud de Perdición no se aplica: las criaturas no tienen efectos.
- Efectos (los 40 de 26.3), pociones (las 46), comida con efectos, leche, absorción.
- Experiencia con orbes, niveles, experiencia de menas, criaturas y cría; muerte con pantalla, orbes y botín.
- Criaturas: vaca, cerdo, oveja y gallina (cría, crías, huevos) y zombi, esqueleto (flechas), araña, creeper (explota) y enderman, con IA de objetivos y aparición por luz de vanilla. Botín de las tablas `entities/*`.
- Proyectiles: arco cargado, flechas que se clavan, bola de nieve, huevo, perla de ender.

### Progresión (fase 6)

- **Componentes de objeto** (`domain/components/`): `ItemStack` sigue siendo `Copy` con un parche internado. Nombre, lore, rareza, daño, durabilidad, pila máxima, irrompible, encantamientos, coste de reparación, poción, contenido de shulker y crudos (lo que no se entiende vuelve al cliente idéntico). Es el único modelo: el desgaste de combate es su componente `damage` y la poción su `potion_contents`.
- Recetas del data pack (2042), rejilla 2×2 y mesa 3×3, libro de recetas.
- Contenedores con el motor de clic de vanilla: cofres (dobles), barril, cofre de ender, shulker, hornos (los tres), tolva, dispensador, soltador, soporte de pociones, compostador. Mesas: yunque, piedra de afilar, herrería, cortapiedras, encantamientos, cartografía.
- Encantamientos del data pack (toque de seda y fortuna activos al romper), logros (1866) con su árbol, estadísticas y botín de cofres (`chests/*`).
- Una sola experiencia del jugador (la de `domain/experience.rs`), guardada con el progreso.

### Multijugador, comandos y operación (fases 7 y 9)

- `mc-commands`: Brigadier completo (árbol, retroceso, autocompletado, selectores, coordenadas `~ ^`, componentes de texto, reglas de juego, marcadores, equipos, barras de jefe).
- Comandos de vanilla con sus permisos y mensajes traducibles: chat (`/msg`, `/tellraw`, `/title`...), jugador (`/gamemode`, `/tp`, `/give`, `/clear`, `/kill`), mundo (`/time`, `/weather`, `/difficulty`, `/gamerule`, `/setblock`, `/fill`, `/clone`, `/seed`), administración (`/op`, `/ban`, `/whitelist`, `/kick`, `/save-all`, `/stop`...), `/scoreboard`, `/team`, `/bossbar`, y **`/effect`, `/xp`, `/enchant` y `/summon`** enchufados a los sistemas de las fases 3 y 6 (`application/game_hooks.rs`).
- Lista de jugadores con modo y latencia, motd e icono, chat de jugador separado del de sistema, freno de spam, aventura y espectador, anti-trampas (velocidad, alcance de rotura, colocación y golpe).
- Red: difusión con `Arc` comprimida una vez; bloques y luz solo a quien tiene el chunk; ritmo de chunks como `PlayerChunkSender`; búfer de escritura TCP.
- `server.properties` completo, registro en `logs/`, consola con panel de arranque (cara del creeper, el mismo texto sin color en `logs/latest.log`), RCON, Query y cierre ordenado que espera a que las sesiones guarden.

### Compatibilidad (fase 10)

- `mc-protocol-java`: traductor en el transporte para clientes Java 26.2 (776) y 26.1 (775) con `enable-java-compatibility=true` (solo con `server-version=26.3`). Tablas de bloques, objetos, entidades, sonidos, menús, registros y tags por versión.
- `mc-bedrock`: puerta RakNet (UDP) y NetherNet (TCP `GET`/`POST /v1/join` y WebRTC) en `bedrock-port`. Un cliente 26.62 entra a la sesión Java: terreno, inventario, modo, vida, criaturas de tierra, objetos tirados, golpe y cofres (abrir, mover objetos, cerrar). El resto del combate no. El detalle está en [docs/rondas/traduccion-bedrock.md](docs/rondas/traduccion-bedrock.md). Ningún teléfono se ha probado en esta pasada.

## Diferencias con vanilla que hay que conocer

Lo más visible; cada ronda tiene su lista en `docs/rondas/`.

- **Generación**: los ruidos "legacy" de flores y geodas son un ruido de valor parecido, no `PerlinSimplexNoise`; el Nether y el End siembran sus ruidos con Xoroshiro aunque piden `legacy_random_source` (otra forma para la misma semilla). Faltan bambú, musgo, espeleotemas, corales, icebergs, fósiles, sculk y deltas de basalto. Una característica sin portar no coloca nada. Las mazmorras y los cofres de estructura se ponen como bloque, sin botín. La puerta de regreso del End coloca el bloque y la roca madre; el destino del portal no se guarda.
- **Entidades de bloque en las tres dimensiones**: cofres, hornos, tolvas y el resto se abren y se guardan igual en el Nether y el End. En `block-entities.txt` una línea sin `dim` es del overworld; el Nether y el End añaden `dim=the_nether` o `dim=the_end`. Las mazmorras siguen colocando el cofre sin botín.
- **Aparición natural solo en el overworld** (los pesos son los suyos); lo invocado vive en cualquier dimensión.
- **Criaturas**: si el paso recto cabe van en línea; si hay un muro, un camino corto de cuatro direcciones (suben un bloque; las pasivas no bajan más de uno, los monstruos hasta tres). No es el A* de vanilla. Caen con el mismo daño de caída que el jugador y se ahogan si la cabeza queda bajo el agua.
- **Pistones**: empujan con `moving_piston` (el bloque real llega al tercer tic) y el slime y la miel arrastran a sus vecinos, menos entre sí. No empujan entidades. **Árboles por retoño** simples (los de la generación sí son los de vanilla).
- **Dispensadores**: sueltan el objeto (sin los comportamientos especiales de flechas, cubos o fuegos artificiales) y el soltador no mete en el contenedor de delante.
- **`/enchant`**: el gancho valida el nombre y el nivel máximo; si el objeto de la mano no lo admite, el comando ya contestó con éxito y la sesión se lo dice solo al jugador afectado. Irrompibilidad sí anula puntos de desgaste al gastar la pila.
- **Traductor Java**: se descartan los paquetes sin traducción segura. El chat de jugador (`DisguisedChat`) y el árbol de comandos ya se traducen a 26.2 y 26.1. El tipo de chat se remapea; un tipo que el cliente no tiene no se manda. En el árbol, los tipos compartidos conservan el id, `uuid` pasa de 61 a 56 y los cinco tipos que solo existen en 26.3 se escriben como texto entrecomillado. Un tipo de argumento desconocido tira el paquete. Siguen fuera las recetas, los logros, los paquetes de combate nuevos (daño, partículas, explosiones, enfriamiento) y cualquier objeto con componentes. Ningún cliente 26.2 o 26.1 se ha conectado de verdad. Bedrock 26.62 entra por NetherNet a la sesión: inventario, modo, vida, criaturas, golpe y cofres están traducidos en pruebas. Ningún teléfono se ha probado en esta pasada.
- Los ticks programados, la salida de los comparadores, las barras de jefe, los marcadores y los equipos viven en memoria: se pierden al reiniciar.
- `view-distance` acota lo que pide el cliente (y nunca pasa de 10, el máximo de este protocolo). `online-mode=true` sigue en offline.
- **Aparición**: `PlayerSpawnFinder` elige la primera columna del radio con suelo sólido (no hojas) y dos huecos. El orden es fijo, la del origen primero; vanilla baraja los candidatos.
- **Luz al entrar**: el tic de bloques y la aparición de criaturas no reconstruyen la luz propagada de un chunk frío. Usan la columna (cielo en vertical y luz de bloque en esa misma columna). La luz completa se calcula al mandar el chunk. En reposo, un tic de bloques con un jugador cuesta ~8 ms (`join_bench`).

## Rendimiento de la generación

Medido en este equipo (16 hilos lógicos, otros procesos en marcha: las cifras varían hasta 3×). Mínimos de varias rondas.

| | master (`a3763964`) | `perf/worldgen-rapida` | integración final |
|---|---|---|---|
| ms/chunk, 1 hilo (`worldgen_bench 10 1`) | ~109 | 15 | 15 (con acuíferos) |
| ms/chunk de pared, 16 hilos | ~13 | 1,9 | 2,2 |
| 882 chunks, 16 hilos | 11,5–12,9 s | 1,7 s | 1,95–2,0 s |
| `join_bench`: generar 441 chunks | ~10 s | 0,81 s | 0,79–0,83 s |
| `join_bench`: decorar 361 chunks | — | — | 0,55–0,61 s (16 hilos) |
| `join_bench`: luz + cargas, codificar | 0,6 + 0,3 s | 0,61 + 0,28 s | 0,37 + 0,25 s |
| `join_bench`: un tic de bloques (1 jugador) | — | — | ~7–8 ms |

Hashes de referencia de `worldgen_bench -- 10 16` (no dependen del número de hilos): antes de los acuíferos `58af66742d57d5c5`; **ahora `7c41f7edf83eae47`** (spawn `5531b7d1730e9517`, lejos `44312b6a70efa10d`). `join_bench` imprime además el hash de los bloques decorados de los 441 chunks: **`db8eac2c37baf361`**. Si una optimización cambia alguno, cambió la salida.

```bash
cargo run --release -p mc-network --example worldgen_bench -- 10 16
cargo run --release -p mc-network --example join_bench -- data/minecraft 10
cargo run -p mc-network --example decoration_report   # qué características faltan
```

## Lo que falta, por fases

### 2. El mundo reacciona

- Guardar los ticks programados con el mundo. Un `moving_piston` a medias tampoco se guarda.
- Raíles, gancho de cable trampa, sensor de luz, diana; comparadores que leen contenedores (ya hay entidades de bloque).
- Precipitación (nieve que se acumula, agua que se congela) y pisotear la tierra de cultivo.

### 3. Combate y criaturas

- Criaturas del Nether y del End con sus pesos.
- Ballesta, tridente, pociones arrojadizas y persistentes, `Explode` del TNT.
- Guardar los efectos activos al salir (la experiencia y el desgaste ya se guardan).

### 4 y 5. Terreno y dimensiones

- Las características que faltan (lista arriba) y las estructuras (aldeas, fortalezas, ciudades del End...).
- Biomas de cueva con su decoración (hoy el bioma es el de la celda de 4×4 sin altura).
- Decorar fuera del candado del mundo (hoy en paralelo pero con el mundo bloqueado).
- Daño y cambio de tamaño del borde. El dragón y el destino de las puertas del End (el marco ya se genera).

### 6. Progresión

- Probar con el cliente oficial los paquetes de logros y libro de recetas.
- Telar, ampliar y bloquear mapas, mesa de flechas; tolvas que recogen del suelo; luz al encender un horno.
- Modificadores de botín con componentes (`enchant_randomly`, `set_damage`, `set_potion`, `copy_components`).
- Entidades de bloque por dimensión. Aldeanos, comercio y saqueos.

### 7 y 9. Multijugador y operación

- `/item`, `/data`, `/execute`, `/function`, `/schedule`, `/ride`, `/locate`, `/reload`, `/datapack`, `/debug`, `/setworldspawn`, `/spawnpoint`, `/worldborder`.
- Selectores `nbt`, `scores`, `advancements` y `predicate` (se aceptan pero no filtran).
- Rastreador de entidades por jugador para filtrar el movimiento por distancia.
- Login online y cifrado, chat firmado, aplicar `view-distance`.
- Guardar barras de jefe, marcadores y equipos.

### 8. Sacar el juego de la sesión de red

- `mc-world` sigue sin usarse (y ya no es dependencia de `mc-server`): mudar chunks, luz y ticks.
- Pruebas de sesión con un `Transport` de memoria (hoy solo lo tiene el traductor).
- `mc-network` solo debería codificar paquetes y mantener la conexión.

### 10. Compatibilidad

- Java 1.21–1.21.11 (767–774): un paso `26.1 → 1.21.11` con sus tablas.
- Traducir los paquetes Java que hoy se descartan (combate, recetas, objetos con componentes). El chat de jugador (`DisguisedChat`) y el árbol de comandos ya se traducen.
- **Traducción Bedrock.** El puente ya deja jugar: `StartGame` con el modo real, chunks, movimiento, romper y colocar, inventario, vida, criaturas de tierra, objetos tirados, el golpe y los cofres. Siguen fuera el resto del combate (animaciones, hambre). El detalle está en [docs/rondas/traduccion-bedrock.md](docs/rondas/traduccion-bedrock.md).
- Probar con clientes reales 26.2 y 26.1. Bedrock 26.62 no se ha vuelto a probar con un teléfono en esta pasada.

## Plugins y mods

Entra un subconjunto, no un jar cualquiera. El bus está en `mc-plugins` y la sesión lo consulta solo si hay oyentes.

- `server.properties`: `vanilla`, `paper` y `fabric` son `true` o `false` por separado. Por defecto `vanilla=true`, `paper=false`, `fabric=false`. Con los tres en false el mundo sigue; la marca no dice vanilla.
- Paper: con `paper=true`, jars con `plugin.yml` en `plugins/`. Un mod de Fabric en esa carpeta se rechaza. La fachada de paper-api todavía no arranca una JVM.
- Fabric: con `fabric=true`, jars con `fabric.mod.json` en `mods/`, solo si no traen Mixin. Un plugin de Paper en esa carpeta se rechaza. Un mod con Mixin se rechaza al leer el jar: no hay clases `net.minecraft` que reescribir.
- Los dos lados, cuando la fachada exista, verán el mismo hecho (entrar, salir, romper, colocar, chat, comando, daño, canal de plugin).
- Forge sigue fuera.

Canales: el cliente puede mandar `minecraft:register` y `minecraft:unregister`. La carga de un canal registrado llega al bus.

## Qué no entra en el camino cercano

Forge y NeoForge. Los mods de Fabric con Mixin. NMS y ProtocolLib. Sí entran las traducciones nativas de protocolos Java y Bedrock de la fase 10.
