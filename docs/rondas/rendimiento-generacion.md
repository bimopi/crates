# Ronda: rendimiento de la generación de terreno

Objetivo: que generar un mundo desde cero sea lo más rápido posible sin cambiar ni un
bloque. Rama `perf/worldgen-rapida`.

## Cómo se mide

```bash
MC_DATA_DIR=original/src/data/minecraft \
  cargo run --release -p mc-network --example worldgen_bench -- 10 16
```

`worldgen_bench` genera desde cero dos zonas de 441 chunks (radio 10 alrededor del
spawn y alrededor del chunk (2000, -1500)) con N hilos e imprime el tiempo de pared,
los ms/chunk de pared y por hilo, y un hash FNV-1a de bloques y biomas.

Hash de referencia (el del commit `a3763964`, antes de esta ronda):

| zona | hash |
|---|---|
| spawn | `9800cd96d1cccb3a` |
| lejos | `c0dd1971f4d7e14e` |
| total | `58af66742d57d5c5` |

Cada commit de la ronda da exactamente estos hashes. Además el hash no depende del
número de hilos (comprobado con 1, 3, 4, 8 y 16), y un test nuevo
(`vanilla_compiled::tests::the_compiled_program_matches_the_tree_interpreter_bit_for_bit`)
compara bit a bit el evaluador nuevo con el intérprete de árbol (que sigue siendo el que
validan los oráculos de Java).

`join_bench` (entrada completa sin red) usa ahora el grupo de hilos del servidor.

Ojo al medir en este equipo: otros procesos (juegos, otros agentes) cambian los tiempos
hasta 3×. Las cifras de abajo son el mínimo de varias rondas alternando binarios.

## Resultados (16 hilos lógicos)

| | antes (`a3763964`) | después |
|---|---|---|
| ms/chunk, 1 hilo | 109 | 10,6 |
| ms/chunk por hilo, 16 hilos | 185–190 | 19 |
| 882 chunks (dos zonas), 16 hilos | 11,5–12,9 s | 1,2 s |
| entrada de 441 chunks, 16 hilos | ~6 s | ~0,6 s |
| `join_bench`: generar 441 chunks | ~10 s (8 generadores) | 0,6 s |
| construir el generador | ~0,3–0,5 s por grupo de 8 | 0,27 s una vez por servidor |

Reparto por etapas al principio (CPU de 882 chunks, 16 hilos): densidad 89 s, nivel
preliminar 13 s, superficie 49 s. Al final (4 hilos): densidad ~3,7 s (esquinas 3 s),
preliminar 0,5 s, superficie ~6 s.

## Qué se hizo (por commit)

1. **Bench** (`worldgen_bench`) con hash de referencia.
2. **Árbol de densidad compilado** (`domain/vanilla_compiled.rs`):
   - El árbol resuelto (`Density`, con cada referencia copiada en su sitio) se aplana
     en una lista de nodos con *hash-consing*: los subárboles iguales (`continents`,
     `erosion`, `offset`, `factor`…) son un solo nodo y en cada punto se calculan una vez.
   - Memoria por nodo en arrays con marcas (sin `HashMap`, sin vaciar entre chunks).
     Los nodos que no dependen de `y` se memorizan **por columna**: es la `flat_cache`
     / `cache_2d` de vanilla, y lo que más ganó (los splines del relieve se calculaban
     en cada una de las 49 alturas de esquina de cada columna).
   - Ruidos y terreno antiguo ya creados e indexados. Antes cada muestra buscaba el
     ruido por nombre comparando cadenas y **clonaba el `BlendedFbm` entero** (40 tablas
     de Perlin) en cada evaluación de `old_blended_noise`.
   - `old_blended_noise` solo calcula el límite que usa (como vanilla).
   - Rejilla de esquinas por chunk para cada nodo `interpolated` (como `NoiseChunk`).
   - El relleno de `final_density` calcula las 5×49×5 esquinas columna a columna y
     luego interpola cada bloque; `find_top_surface` (nivel preliminar) aprovecha la
     caché por columna y pasa de 15 ms a <1 ms por chunk.
   - `VanillaChunkGen` comparte con `Arc` todo lo inmutable (`WorldgenShared`:
     programa, reglas, biomas, superficie); cada generador solo tiene su memoria. Crear
     uno es casi gratis.
   - La superficie usa ruidos resueltos al cargar y evalúa las vetas de mineral con el
     programa (`SurfaceWorld::density`); los biomas por celda van en un array fijo.
3. **Biomas**: `ParameterList::find_value` buscaba la hoja candidata y la resultante
   recorriendo el R-tree entero (≈7600 hojas) dos veces por consulta: ~80 µs por celda,
   la mitad del tiempo de la superficie. Ahora hay un array por índice. El clima de las
   celdas de bioma usa una memoria de densidad aparte para no tirar la caché por columna
   del bloque.
4. **Interpolación sin divisiones** (celdas potencia de dos: desplazamientos y máscaras,
   índice base único para las 8 esquinas), ramas pesadas de `compute` fuera de línea, y
   `[profile.release]` con `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`.
5. **Grupo de hilos del servidor** (`application/worldgen_pool.rs`): un hilo por núcleo
   con su generador, común a todas las conexiones (antes hasta 8 hilos y generadores por
   conexión). Cola urgente delante de la de fondo, un chunk pedido por varias sesiones se
   genera una sola vez, y al completar su ventana la sesión pide de fondo dos anillos
   más allá del de la luz (`PREFETCH_RINGS`), con una reserva acotada (512 chunks).
   No se usó rayon: el grupo necesita prioridades y deduplicación entre sesiones, y con
   `Mutex` + `Condvar` son 200 líneas sin dependencias nuevas.

## Probado y descartado

- Memoria de nodo empaquetada (marca y valor en un mismo `struct`, un byte de tipo):
  sin diferencia medible frente al ruido del equipo; se dejó la versión simple.
- Guardar el terreno generado en disco: no se hizo. La generación es determinista y ya
  cuesta ~0,6 s por entrada de 441 chunks con 16 hilos; leer y descomprimir un formato
  propio por región ahorraría poco, y exige invalidarlo por semilla y por versión del
  generador. Si vuelve a hacer falta: un archivo por región de 32×32 chunks en la
  carpeta del mundo (aparte de `world-overrides.txt`, que no cambia), con la semilla y
  una versión del generador en la cabecera, y los estados en `u16` comprimidos con
  `flate2`.

## Qué queda (por impacto)

- **Vetas de mineral en la superficie**: son ~60 % del tiempo de la superficie. Cada
  bloque sólido evalúa dos veces la densidad de veta por el intérprete (~70–100 ns).
  Siguiente paso: evaluación por lotes de una columna (arrays de `y`, con máscara para
  las ramas de `range_choice`) o interpolar la celda entera de una vez.
- **Esquinas de `final_density`** (~3,5 ms/chunk): son ruidos 3D; ganaría con una
  evaluación por lotes de las 49 alturas de una columna (vectorizable) y precalculando
  el factor de los gradientes.
- Los acuíferos, la pizarra profunda y la decoración siguen sin portar (fuera de esta
  ronda): cuando lleguen, su coste irá en las mismas etapas.
- `Session::generators` y `return_generators` quedan como restos vacíos para no tocar
  `mod.rs`/`join.rs` (otros agentes trabajan ahí); se pueden borrar al integrar.

## Después de integrar (rama `integracion/roadmap`)

- `Session::generators` y `return_generators` se borraron. El grupo es uno por datos,
  semilla y **dimensión** (`pool_for(root, seed, dimension)`), con `DimensionGen` por hilo.
- Los acuíferos de las fases 4 y 5 se evalúan con el programa compilado (no con el
  intérprete) y reutilizan la densidad por bloque del relleno: 1 hilo sigue en ~15 ms/chunk.
- Hash nuevo de referencia (cambia a propósito por los acuíferos): total
  `7c41f7edf83eae47`, spawn `5531b7d1730e9517`, lejos `44312b6a70efa10d`. Igual con 1, 3 y
  16 hilos. `join_bench` imprime también el hash de lo decorado (`db8eac2c37baf361`).

