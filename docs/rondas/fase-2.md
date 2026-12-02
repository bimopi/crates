# Fase 2: el mundo reacciona

Ronda que completa la fase 2 del ROADMAP: tick aleatorio, ticks programados, fuego,
redstone mínima completa y la mecha aleatoria del TNT encadenado.

## Cómo está montado

Todo vive en `mc-network`, en módulos nuevos del dominio, con un solo punto de
entrada en el tic del servidor:

| Pieza | Archivo | Qué hace |
|---|---|---|
| Tabla de bloques | `domain/block_state.rs` + `tables/block_table.rs` | Nombre, propiedades, estado por defecto, tags, inflamabilidad, reacción a pistones, conductividad y entidad de bloque de los 1166 bloques. Generada con `tools/gen_block_table.py` desde `blocks.json`, los tags, `Blocks.java`, `FireBlock.java` y `BlockEntityTypes.java`. Las propiedades se leen y cambian con aritmética (los ids recorren las propiedades por orden alfabético, como `StateDefinition`). |
| Direcciones | `domain/facing.rs` | `Direction` de vanilla con los nombres de las propiedades. |
| Ticks programados | `domain/scheduled_ticks.rs` | `(posición, bloque)` con vencimiento y `TickPriority`, sin duplicados; al vencer solo corre si el bloque sigue ahí. También el azar, la cola de cambios por avisar, la salida de los comparadores y el historial de antorchas. |
| Puerto del mundo | `domain/level.rs` | Trait `BlockLevel` (leer/cambiar bloques, luz, clima, ticks). El mundo real (`world_state/ticks.rs`) y `TestLevel` lo implementan: cada mecánica se prueba sin servidor. Incluye `sky_darken` de la línea de tiempo `day` de 26.3. |
| Paso de bloques | `domain/block_update.rs` | Avisa a los 6 vecinos de cada cambio (`from` = la casilla que cambió) y a los vecinos de estos (alcance de la señal fuerte), corre los ticks vencidos y repite hasta 64 rondas por tic. |
| Tick aleatorio | `domain/random_tick.rs`, `domain/trees.rs` | 3 por sección en los chunks a 8 o menos de un jugador. |
| Fuego | `domain/fire.rs` | Port de `FireBlock`/`SoulFireBlock`/`BaseFireBlock`. |
| Redstone | `domain/redstone/` | `signal.rs` (`SignalGetter`), `mod.rs` (polvo), `components.rs`, `piston.rs`. |
| Colocación | `domain/placement_rules.rs` | Orientación de repetidores, comparadores, observadores, pistones, palancas, botones y trampillas; hojas del jugador persistentes; polvo nuevo en cruz. |
| Tic | `application/block_tick.rs` | Llama a `WorldState::step_blocks`, anuncia los cambios, la luz, el botín, el TNT encendido y los bloques que caen. Enchufado en `mc-server/src/main.rs`. |
| Sesión | `application/session/world_reactions.rs` | Pulsar componentes, mechero y carga ígnea, daño del fuego. |

Retoques pequeños en archivos compartidos: `set_block_state` apunta el cambio para la
simulación y ya no tira la luz del chunk si el bloque nuevo emite y frena la luz igual
que el viejo (la hierba que se extiende o el trigo que crece no recalculan la luz);
`light_data::light_state` cubre todos los estados (antes solo el estado por defecto de
cada bloque con objeto: una lámpara encendida, una antorcha de redstone apagada, el
polvo con potencia o el fuego contaban como piedra opaca y sin luz).

## Qué está hecho

**Tick aleatorio** (`randomTickSpeed` 3 por sección):
- Hierba y micelio: se extienden a la tierra con luz ≥ 9 encima y mueren (pasan a tierra) bajo un bloque opaco o agua.
- Trigo, zanahoria, patata y remolacha con `getGrowthSpeed` exacto (tierra húmeda, filas, diagonales) y luz ≥ 9; la remolacha salta 1 de cada 3.
- Tallos de melón y calabaza: crecen a 7, ponen el fruto a un lado sobre su suelo y pasan a tallo unido; si se quita el fruto vuelven a tallo de edad 7.
- Caña de azúcar y cactus hasta 3 de alto (edad 15), con la flor de cactus de 26.3; se rompen sin apoyo (caña sin agua al lado, cactus con un sólido al lado).
- Bambú (desde el retoño de bambú, hojas pequeñas/grandes, `stage`, hasta 16).
- Retoños: luz ≥ 9 y 1/7 por tick, `stage` 0 → 1 → árbol.
- Hojas: distancia al tronco (`prevents_nearby_leaf_decay`) que se recalcula al cambiar un vecino; a 7 y no persistentes se pudren soltando su botín. Las que pone el jugador son persistentes.
- Hielo (luz de bloque > 10) pasa a agua; capa de nieve (luz de bloque > 11) desaparece soltando su botín.
- Tierra de cultivo: se hidrata con agua a 4 bloques o lluvia, se seca y vuelve a tierra si no tiene cultivo encima.
- Lava: prende fuego cerca de lo inflamable (`LavaFluid.randomTick`).

**Fuego**: mechero y carga ígnea (esta se gasta en supervivencia) ponen fuego normal o
de almas donde aguanta; el mechero sobre TNT lo enciende. Propagación, consumo de
bloques (`checkBurnOut` 300/250 y −50 en biomas húmedos), edad, `infiniburn`
(netherrack, magma), apagado con lluvia, fuego sin apoyo que se apaga y TNT que el fuego
enciende. Dentro del fuego el jugador recibe 1 de daño (2 en el de almas) cada 10 tics y
queda ardiendo 8 segundos; el creativo no.

**Redstone**:
- Señal fuerte/débil como `SignalGetter`, bloques conductores, antorcha que alimenta el bloque de encima, palanca y botón que alimentan su soporte, placa que alimenta el de abajo.
- Polvo: potencia desde cualquier fuente (no solo palancas), subida y bajada en diagonal, conexiones de vanilla (`getConnectingSide`, puntos, cruces y líneas que se prolongan) y solo alimenta hacia donde apunta.
- Lámpara (se apaga 4 tics después), antorcha de redstone (2 tics, se quema con 8 cambios en 60 tics y vuelve a los 160), repetidor (retardo 1–4 con clic, bloqueo lateral, prioridades y pulso mínimo), comparador (comparar y restar con clic, salida guardada), botón de piedra 20 tics y de madera 30, placas de presión de madera, piedra y de peso (con jugadores, criaturas y objetos), observador (pulso de 2 tics), puertas, trampillas y puertas de valla con energía (las de hierro no se abren a mano; trampillas de madera y puertas de valla sí), TNT con energía.
- Pistón y pistón pegajoso: empujan hasta 12 bloques, rompen lo que es `POPPED` soltando su botín, no mueven obsidiana, roca madre, entidades de bloque ni pistones extendidos, conexión "cuasi" del bloque de encima, y cabeza/base se mantienen juntas. El slime y la miel arrastran a sus vecinos (no entre sí). El movimiento pasa por `moving_piston` dos tics y el bloque queda al tercero (`blockEvent`).

**TNT**: la que enciende una explosión tiene mecha al azar `nextInt(20) + 10` (10 a 29
tics, igual que `TntBlock.wasExploded`; la petición decía 10–30, vanilla nunca da 30).

## Diferencias con vanilla

- Los pistones no empujan entidades (el slime no las lanza). El `moving_piston` vive en memoria: si el servidor se cierra a mitad de la animación, el bloque se queda a medias.
- Los árboles son simples (tronco recto y copa redonda o cónica). No hay roble grande, árboles 2×2 (roble oscuro y roble pálido no crecen), abeto/jungla gigantes ni ramas de acacia; el mangle no crece.
- El azar no reproduce la secuencia de vanilla (solo sus distribuciones).
- No hay comparadores leyendo contenedores, pasteles, compostadores ni marcos (no hay entidades de bloque todavía); solo leen señal.
- `isFaceSturdy` y `isRedstoneConductor` se aproximan con la opacidad de la luz y los marcados del registro.
- La lluvia se decide por bioma (sin temperatura por altura) y por un techo buscado hasta 64 bloques arriba.
- Corrección: el fuego que no aguanta deja de propagarse en ese tick (vanilla lo quita y sigue propagando desde la casilla vacía).
- Los ticks programados, la salida de los comparadores y el historial de antorchas no se guardan: tras reiniciar, un fuego no vuelve a avanzar hasta que algo cambie a su lado.
- Sin precipitación (nieve que se acumula, agua que se congela).

## Pendiente

- Guardar los ticks programados con el mundo (fase de guardado).
- Árboles de vanilla con sus features; tallos y retoños con harina de hueso.
- Dispensador, soltador, tolva, raíles, gancho de cable trampa, sensor de luz, diana y lectores de contenedores para el comparador.
- Pisotear la tierra de cultivo y la precipitación.
