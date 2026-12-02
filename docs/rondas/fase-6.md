# Fase 6: progresión

Ronda de la fase 6 del ROADMAP: componentes de objeto, encantamientos, recetas,
contenedores, mesas de trabajo, logros, estadísticas, libro de recetas y botín de
cofres. El código nuevo vive en módulos propios; en los archivos compartidos solo
hay enganches de una o dos líneas.

## Dónde está cada cosa

| Pieza | Archivo |
|---|---|
| Propiedades fijas de los objetos (pila, durabilidad, encantabilidad, casilla de equipo, reparación, resto, combustible, compostaje) | `mc-registry/src/domain/item_properties.rs`, tabla generada con `tools/gen_item_properties.py` |
| Componentes de objeto (`DataComponentPatch`) | `mc-network/src/domain/components/` |
| Códec de red de los componentes | `mc-network/src/application/codec/components.rs`, `codec/item.rs` |
| Recetas | `mc-network/src/domain/crafting/` y su carga en `adapters/gameplay_data.rs` |
| Encantamientos (data pack, mesa, compatibilidad) | `mc-network/src/domain/enchanting.rs` |
| Motor de clic de vanilla y menús | `mc-network/src/domain/containers/menu.rs` |
| Mesas de trabajo (yunque, piedra de afilar, herrería, cortapiedras, mesa de encantamientos, cartografía) | `domain/containers/stations.rs` |
| Entidades de bloque, hornos, tolvas | `domain/containers/block_entities.rs` |
| Soporte de pociones | `domain/containers/brewing.rs` |
| Experiencia | `domain/containers/experience.rs` |
| Paquetes de la fase 6 | `domain/progression_packets.rs`, `codec/packet/progression.rs` |
| Datos compartidos y guardado del progreso | `application/gameplay.rs` |
| Tic de entidades de bloque | `application/block_entity_tick.rs` |
| Sesión: contenedores | `application/session/containers.rs` |
| Sesión: logros, libro, estadísticas | `application/session/progression.rs` |
| Logros, árbol, estadísticas, libro de recetas | crate `mc-progress` |
| Botín de cofres y toque de seda/fortuna | `mc-server/src/loot_drops.rs` (`ChestLoot`, `drops_with_tool`) |

## Decisiones

- **`ItemStack` sigue siendo `Copy`.** El parche de componentes se interna en una
  tabla global (`ComponentsRef`, un `u32`); el 0 es "sin componentes". Comparar y
  apilar sigue costando lo mismo y el código de otros agentes que copia pilas no se
  rompe. Lo único que cambia es que un literal `ItemStack { count, item_id }`
  necesita `components` (o usar `ItemStack::new(id, count)`). Los parches no se
  liberan: el número de combinaciones distintas (daño × encantamientos × nombre)
  es pequeño en la práctica; está documentado en `interner.rs`.
- **API genérica de durabilidad y efectos** para el agente de combate:
  `max_damage`, `damage`, `with_damage`, `damaged_by`, `is_damageable`,
  `enchantments`, `enchantment_level`, `with_enchantments`, `max_stack_size`,
  `same_item_components`, `with_count`, `shrink`, `component`, `edit`.
- **Lo que no se entiende se conserva.** Del cliente (creativo) los componentes
  llegan delimitados; un tipo que no se interpreta queda como `Component::Raw` y
  vuelve al cliente idéntico, y se guarda en hexadecimal.
- **Guardado compatible.** `players.txt` acepta un cuarto campo opcional por
  casilla (`casilla,objeto,cantidad,componentes`); los archivos de antes se leen
  igual. Las entidades de bloque van en `block-entities.txt` y el progreso de cada
  jugador (logros, recetas, estadísticas, experiencia, cofre de ender, semilla de
  encantar) en `player-progress/<nombre>.txt`: archivos nuevos, nada se reescribe.
- **Ids de red** verificados contra `original/`: componentes por orden de
  `DataComponents`, encantamientos por el registro sincronizado (orden alfabético,
  se toma del catálogo al arrancar), pociones y efectos por orden de registro,
  menús por `MenuType`, paquetes por el orden de `GameProtocols`.
- **Ticks de 26.3.** El alto horno y el ahumador usan las mismas recetas de 200 tics
  pero cuecen al doble (`fast_speed_multiplier`) y queman el combustible al doble.
  La destilación sale de las 279 recetas `minecraft:brewing` del data pack.

## Hecho

- Componentes: nombre, nombre de objeto, lore, rareza, daño, durabilidad máxima,
  pila máxima, irrompible, encantamientos y encantamientos guardados, coste de
  reparación, brillo, color teñido, poción, contenido (shulker) y crudos.
- Encantamientos del data pack (43), tags de la mesa, conjuntos exclusivos,
  algoritmo de la mesa (`selectEnchantment`, `getEnchantmentCost`) con el
  `java.util.Random` exacto. Toque de seda y fortuna activos al romper.
- Recetas: las 2042 del data pack cargan sin errores (shaped con espejo,
  shapeless, transmute, dye, imbue, reparación, vasija decorada, cohete, cocina de
  los cuatro hornos, cortapiedras, herrería transform y trim, destilación).
  Especiales sin portar: estandartes, escudo, estrellas de fuegos, ampliar mapas,
  clonar libros.
- Rejilla 2×2 del inventario y mesa de crafteo 3×3, con mayús-clic que fabrica en
  bucle, restos (cubos), devolución al cerrar y al salir.
- Motor de clic de vanilla completo para cualquier menú: coger, soltar, partir,
  mayús-clic con el `quickMoveStack` de cada menú, tecla numérica y mano
  secundaria, tirar, clonar en creativo, arrastrar (los tres tipos) y doble clic.
  Respeta la pila máxima de cada objeto y los componentes al apilar.
- Contenedores, en las tres dimensiones: cofre, cofre doble (se juntan al colocar), cofre atrapado, barril
  (se abre), cofre de ender (por jugador), shulker (no admite shulkers, se lleva el
  contenido al romperse), horno, alto horno, ahumador (combustible, tiempo,
  experiencia al sacar, se enciende el bloque), tolva (empuja y tira cada 8 tics,
  respeta las caras de hornos y soportes), dispensador y soltador (menú),
  soporte de pociones, compostador (probabilidades del data pack, nivel 7→8 a los
  20 tics, polvo de hueso).
- Mesas: yunque (reparar, combinar, libros, renombrar, coste y límite de 40,
  desgaste del 12 %), piedra de afilar (quita encantamientos, da experiencia),
  herrería (netherita y adornos), cortapiedras (lista sincronizada con el
  cliente), mesa de encantamientos (estanterías, pistas, lapislázuli y niveles),
  cartografía (solo clonar mapas).
- El contenido de un contenedor cae al romperlo a mano o si su bloque desaparece
  (explosión).
- Experiencia: puntos, niveles y `SetExperience`.
- Logros: los 1866 del data pack, árbol colocado con `TreeNodePosition`,
  visibilidad como vanilla, progreso por criterio con su fecha, recompensas de
  recetas y experiencia, aviso en el chat. Disparadores: `inventory_changed`,
  `recipe_unlocked`, `recipe_crafted`, `placed_block`, `consume_item`,
  `enchanted_item`, `filled_bucket`, `brewed_potion`, `tick`.
- Libro de recetas: recetas conocidas, nuevas resaltadas, ajustes de las cuatro
  pestañas, `PlaceRecipe` (pone los ingredientes) y conjuntos de propiedades
  (`UpdateRecipes`).
- Estadísticas: minado, fabricado, usado y las personalizadas de interacción con
  bloques, tiempo jugado, `enchant_item` y `leave_game`; se mandan con
  `ClientCommand` 1.
- Botín de cofres: un contenedor con tabla pendiente (`loot=` en el archivo) se
  rellena con `chests/*` al abrirse.

## Pruebas

- Unitarias de todo lo anterior, incluidas las que cargan el data pack real:
  todas las recetas, encantamientos y logros, y casos de vanilla (pico de
  diamante, arco espejado, lingote en horno y alto horno, herrería de netherita,
  teñir una caja de shulker sin perder el contenido, clonar mapas).
- `crates/mc-network/tests/containers_e2e.rs` (ignorada): contra un servidor en
  marcha (`MC_TEST_PORT`), entra, comprueba los paquetes de la fase 6, fabrica
  tablones en la rejilla 2×2 y coloca y abre un cofre. Pasó contra el binario de
  esta rama (sin cliente oficial: falta probar con el cliente 26.3).

## Pendiente

- Probar con el cliente oficial los paquetes nuevos (sobre todo logros y libro de
  recetas, que se descartan enteros si un byte no cuadra).
- Telar (patrones de estandarte), ampliar y bloquear mapas, mesa de flechas.
- Agacharse para colocar sobre un cofre (la sesión no lee `PlayerCommand`) y cofre
  tapado por un bloque sólido encima.
- Tolvas que recogen objetos del suelo (`hopper_absorb` está, falta llamarlo desde
  el tic de los objetos) y tolvas con compostadores.
- Activar dispensadores y soltadores con redstone (lo hace el agente de redstone:
  basta escoger una casilla con objeto y soltarla).
- Luz al encender o apagar un horno (se cambia el bloque pero no se recalcula).
- Modificadores de botín con componentes (`enchant_randomly`, `set_damage`,
  `set_potion`, `copy_components`...): `mc-loot` aún da id y cantidad.
- Estadísticas de recoger, tirar, romper herramientas, muertes y distancias;
  disparadores de criaturas, ubicación y dimensiones.
- La experiencia de horno y piedra de afilar se da directamente (no hay orbes).
- La experiencia vive en el progreso de la fase 6 (`PlayerExtras`): si combate
  añade la suya, hay que unificarla.
