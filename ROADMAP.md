# Roadmap

Servidor de Minecraft en Rust con versión base elegida en `server.properties` (hoy solo 26.3, protocolo 777). El cliente oficial ya entra, camina, construye y ve a otros jugadores. Esto lista lo que falta para que el juego deje de ser un plano de piedra con reglas a medias y llegue, por partes, a un servidor vanilla reconocible.

La paridad total con el servidor de Mojang son miles de bloques, entidades, recetas y paquetes. Aquí están los sistemas, no cada id. Cada fase se apoya en la anterior. No se reescribe `world-overrides.txt` ni `players.txt`: si un dato nuevo tiene que guardarse, se añade con un formato que siga leyendo los archivos actuales.

## Siguiente paso

La prioridad de plataforma es la compatibilidad nativa: el administrador elige la versión base en `server.properties`; Crate traducirá clientes Java 1.21 o posteriores y clientes Bedrock sin que el jugador instale plugins. Hoy solo está compilado el perfil 26.3. El handshake deja entrar al protocolo 777 nativo y rechaza explícitamente los protocolos anteriores: todavía no hay traducción entre versiones.

La fase 1 está completa. En la fase 2 ya están la propagación del polvo de redstone desde una palanca encendida (15 niveles, uno menos por bloque) y la TNT: se enciende con energía vecina, tiene fusible de 4 segundos, explota con radio 4 (el obsidiano y la roca madre resisten) y enciende en cadena a las TNT cercanas. El daño de la explosión a los jugadores también está: depende de la distancia y de la parte del cuerpo visible desde el centro; el creativo es inmune. El agua y la lava fluyen, se recogen con cubo, ahogan, queman y al tocarse dejan obsidiana, adoquín o piedra. Las actualizaciones de vecinos ya hacen caer antorchas sin soporte, rompen cultivos fuera de tierra de cultivo y mantienen juntas las dos mitades de las puertas; las puertas de madera y cobre se pueden abrir a mano. Los bloques destruidos ya sueltan el botín de su tabla de vanilla, también en las explosiones (ver [CONTINUAR.md](CONTINUAR.md)). Pendiente: crecimiento por ticks aleatorios, lámparas y el resto de la redstone.

Diferencias de la TNT con vanilla que hay que revisar: en vanilla el fusible de las TNT encendidas por una explosión es aleatorio (10–30 tics); aquí depende del id (10–29 tics). Por revisar también: el orden exacto en que se encienden y explotan las de la cadena.

## Ya está

- Handshake, estado, ping, login offline y configuración. Se envían 32 registros y los tags del data pack.
- Mundo generado con el port del generador de vanilla 26.3 (semilla fija `0x5EED_0C0F_FEE1_2026`, `vanilla_chunk::WORLD_SEED`): densidad, biomas multi-ruido y reglas de superficie reales. El spawn (0,0) cae en un bosque sobre hierba. La ventana va del radio que pide el cliente (hasta 10, 21×21) y sigue al jugador y a `/tp`.
- Los bloques cambiados se guardan en `world-overrides.txt` cada 2 segundos, solo si hubo un cambio real.
- Creativo: vuelo, rotura instantánea, cualquier bloque del registro se coloca con su estado por defecto, sin gastar el objeto.
- Supervivencia: vida, saturación, hambre, tiempos de rotura aproximados, el bloque suelta su objeto, colocarlo gasta uno, el hambre mata en difícil y reaparecer llena la vida en el origen.
- Inventario completo: las 36 casillas, la armadura y la mano secundaria, con el objeto del cursor y el clic del contenedor (coger, soltar, apilar, partir con el botón derecho, mayús-clic, tecla numérica, tirar y clonar en creativo). La armadura y la mano secundaria se ven en los demás jugadores. Al morir, el inventario cae al suelo.
- Comer: la comida del registro sube hambre y saturación (nutrición × modificador × 2) tras el segundo y medio de uso de vanilla. Se gasta un objeto y la comida que siempre se puede comer (manzana dorada, estofado sospechoso, botella de miel, fruta chorus) funciona con el hambre llena. Tirar con la tecla y el intercambio con la mano secundaria también están.
- Rotura real: cada bloque tiene su dureza del registro y su herramienta. La velocidad sale del material (madera 2, oro 12, piedra 4, cobre 5, hierro 6, diamante 8, netherita 9) y el objeto solo cae si la herramienta es la correcta y del nivel suficiente: un pico para la piedra, una pala para la tierra, etc. La roca madre no se rompe.
- Colocar orientado: la cara pulsada decide. Los troncos y los pilares cogen el eje, las escaleras, las losas y los hornos eligen su mitad o su frente según el jugador y la cara, y las antorchas van de pie o de pared.
- Guardado: `players.txt` guarda por jugador posición, modo, vida, hambre e inventario de las 46 casillas; `world-overrides.txt` empieza con la hora, la dificultad y el clima y sigue con los bloques. Los dos formatos antiguos se siguen leyendo.
- Escritura atómica: `world-overrides.txt` y `players.txt` se escriben en un temporal del mismo directorio, se bajan a disco y se renombran, así que un cierre a medias no los vacía.
- Cierre limpio: Ctrl+C guarda el mundo antes de salir, y cada jugador se guarda cada 2 segundos, así que apagar el proceso deja el último guardado escrito.
- Hora y clima: el reloj avanza solo (20 tics por segundo) y la lluvia y la tormenta cambian por su cuenta con duraciones parecidas a vanilla; todo se anuncia a los jugadores y quien entra lo ve. Se guardan.
- Luz de bloques y de cielo: cada chunk lleva su luz real (el aire y el cielo a 15, la piedra a 0, las antorchas y el glowstone emiten). Al poner o quitar un bloque se recalcula el chunk y se manda una actualización de luz, sin reenviar el chunk. Los chunks sin ediciones usan una luz por defecto para no calcular 441 al entrar.
- Bloques que caen: arena, arena roja, grava, yunques, pólvora de hormigón y huevo de dragón. Al quedarse sin apoyo se vuelven entidad, caen con gravedad y vuelven a colocarse donde aterrizan; si el hueco está ocupado sueltan su objeto. Al picar bajo una columna, cae entera.
- Agua y lava: un cubo coloca la fuente en la cara pulsada y la recoge de una fuente; al fluir de lado, el agua baja un nivel por bloque y la lava dos en el Overworld. Ambas caen en columna y, al quitar la fuente, lo que fluía se seca. Se puede entrar: la cabeza bajo el agua gasta 15 segundos de aire y luego quita un corazón por segundo; la lava quita dos corazones cada medio segundo y deja ardiendo 15 segundos (un punto por segundo). El agua apaga el fuego y anula la caída. El creativo no se ahoga ni se quema. Una fuente de lava junto al agua pasa a obsidiana, la lava que fluye a adoquín, y la lava que cae sobre agua deja piedra.
- TNT: la explosión daña a los jugadores según distancia y exposición; los bloques sólidos reducen el daño al tapar los rayos de muestra, y el creativo no recibe daño.
- Reloj de 20 ticks, aparte del socket. El hambre usa el tiempo de cada jugador. Un silencio largo no simula más de 20 ticks de objetos ni más de 40 de vida.
- Colisión: una posición imposible no se acepta y el cliente vuelve a la última válida. Un bloque no se coloca dentro del cuerpo. Vale también en creativo.
- Objetos del suelo: salto, gravedad, se paran sobre el bloque, esperan 10 ticks para recogerse y las pilas iguales se fusionan hasta 64.
- Daño de caída: tres bloques no hacen nada y cada bloque de más quita medio corazón. En creativo o volando no cuenta. Por debajo de y=-128 el vacío quita dos corazones por tick, también en creativo.
- Terreno conectado al juego: cada chunk cargado se genera con el port de vanilla 26.3 y se cachea (bloques y biomas reales); encima mandan las ediciones del jugador. El spawn y `/spawn` usan la superficie real. Pendiente del generador: acuíferos, menas, pizarra profunda y decoración (árboles, pasto); las cuevas que salen del árbol de densidad sí están. La generación por bloque es lenta (~3 s por chunk en esta zona), así que una entrada de 441 chunks tarda unos 21 minutos la primera vez.
- Criaturas pasivas: vacas, cerdos, ovejas y gallinas que aparecen en la llanura, deambulan por la hierba y desaparecen lejos de los jugadores. No se guardan; se regeneran al reiniciar. Sin combate ni tablas de botín.
- Otros jugadores: movimiento relativo, giro de la cabeza y objeto en la mano. La piel es la de Steve o Alex.
- Tablas de botín de vanilla (`mc-loot`): las 1450 tablas del data pack cargan; al romper un bloque en supervivencia o con TNT sale lo que dice su tabla (adoquín de la piedra, diamante de la mena, pedernal de la grava, retoños y manzanas de las hojas, semillas del trigo, losa doble...). Las explosiones juntan el botín en pilas de hasta 16. Falta que los objetos tengan encantamientos para que el toque de seda y la fortuna se activen.
- Registro de objetos de 26.3 (`mc-registry`): id de protocolo ↔ nombre, generado de `Items.java` con `tools/gen_item_registry.py`.
- Chat de sistema, keepalive y estos comandos: `/help`, `/spawn`, `/list`, `/say`, `/me`, `/tp`, `/gamemode`, `/weather`, `/difficulty`, `/time`, `/block`.

## Cómo está partido el código

El juego de verdad vive en `mc-network`. La sesión (`application/session/`) está partida por tema: cada archivo es otro `impl Session` del mismo módulo, así que los campos siguen siendo privados. El códec de paquetes está en `application/codec/packet/` (`decode` y `encode`). El mundo (`domain/world_state/`) sigue el mismo corte. Las tablas grandes del registro —rotura, colocación, objetos, luz, bloques que se usan y polvo de redstone— están en `domain/tables/` y se reexportan con el mismo nombre.

Estos crates existen y el servidor no los usa para jugar:

| Crate | Qué hay | Qué falta |
|---|---|---|
| `mc-shared` | `Identifier` | NBT de verdad, posiciones, texto, utilidades compartidas |
| `mc-world` | `BlockPos` y un almacén en memoria | Chunks, luz, fluido, ticks, el mundo que hoy guarda `mc-network` |
| `mc-commands` | Un dispatcher vacío de juego | Los comandos que hoy parsea `mc-network` a mano |
| `mc-registry` | Un registro de tags de juguete | Los registros y tags que hoy carga `mc-network` |
| `mc-progress` | Un tipo `Advancement` | Logros, estadísticas y libro de recetas |
| `mc-server` | Enchufa la red, el guardado y el reloj de 20 ticks | El apagado que espera a guardar |

Mientras el juego siga creciendo dentro de la sesión de red, cada sistema nuevo es más difícil de probar. La mudanza a esos crates es una fase propia, no un requisito para el tick.

## Fases

### 1. Un mundo con reloj y con suelo

Fase completa. El jugador deja de atravesar el escenario y el servidor simula aunque nadie mande paquetes.

### 2. El mundo reacciona

- Agua y lava: flujo, cubos, ahogo, quemadura y la reacción al tocarse ya están. Una fuente sobre suelo forma un charco de 113 bloques, como vanilla.
- Entrada al mundo: el cliente recibe la paquetería comprimida y los chunks sin ediciones se codifican una sola vez. Entrada en caliente: unos 0,1 s para 441 chunks (antes 1,45 s). Enviados por cable: 137 KB (antes 15,6 MB).
- Actualización de vecinos: antorchas de suelo y pared, cultivos que necesitan tierra de cultivo y puertas dobles ya reaccionan a sus vecinos; las puertas de madera y cobre abren a mano y las de hierro siguen la regla vanilla de requerir energía.
- Redstone mínimo: polvo, antorcha, repetidor, comparador, palanca, botón, placa de presión y pistón.
- Tick aleatorio: hierba, cultivos, hojas, hielo.
- Fuego y explosiones de TNT.

### 3. Combate y criaturas

- Golpe, enfriamiento, retroceso y animación del brazo.
- Armadura, mano secundaria, escudo y durabilidad.
- Experiencia y niveles.
- Pociones y efectos.
- Criaturas pasivas, hostiles y neutrales, con ia, spawn y desaparición.
- Tablas de botín: hechas para bloques. Falta el botín de criaturas (`killed_by_player`, `enchanted_count_increase`).
- Proyectiles: flecha, bola de nieve, perla, poción.
- Sonido y partículas de golpear, romper, colocar y herir.

### 4. Un terreno generado

- Generación por ruido: biomas, cuevas, menas, árboles, lagos y estructuras.
- El suelo de piedra actual sigue siendo el mundo ya guardado. La generación nueva solo rellena columnas que no tengan datos.
- Formato de chunks por región, o uno propio indexado. Un único texto con cada bloque cambiado no aguanta un mundo generado.
- Mapas de altura dentro del paquete de chunk.
- Distancia de visión: el radio es el que pide el cliente, acotado a 10 (el valor por defecto de vanilla). Cargar muchos chunks de golpe puede dar tirones; si pasa, repartir la carga entre ticks.
- Borde del mundo y protección del spawn.

### 5. Otras dimensiones

- Nether y End, con su tipo de dimensión, su generación y su horario.
- Portales de obsidiana y del End, y la plataforma de llegada.
- Ancla de reaparición y cama, para que reaparecer no sea siempre el origen.
- Perla de ender y fruta chorus como viaje, cuando existan las entidades.

### 6. Progresión

- Mesa de crafteo y la cuadrícula 2×2 del inventario. Recetas del data pack.
- Horno, ahumador, alto horno, cofre, barril, tolva, dispensador, soltador y vagoneta.
- Yunque, mesa de encantamientos, soporte de pociones y mesa de herrería.
- Aldeanos, comercio y saqueos.
- Logros, estadísticas y libro de recetas, usando `mc-progress`.
- Encantamientos, nombres, daño y el resto de componentes de objeto. Hoy un objeto es id y cantidad.

### 7. Multijugador de servidor

- Pieles firmadas o el perfil que manda el cliente.
- Chat firmado, acuses y mensajes de sistema separados del chat del jugador.
- Lista de jugadores con latencia, modo y nombre mostrado.
- Operadores, permisos, lista blanca, expulsar y bloquear.
- Modo aventura y espectador.
- `/tp` a otro jugador, `/give`, `/gamemode` sobre otro, `/effect`, `/xp`, `/kill`, `/summon`, `/fill`, `/setblock`, `/gamerule`, `/save-all` y `/stop`.
- Mensajes privados, títulos y barra de jefe.
- Marcadores y equipos.
- Anti-trampas mínimo: velocidad, alcance de rotura y alcance de golpe. Hoy el servidor acepta cualquier posición.

### 8. Sacar el juego de la sesión de red

- `mc-world` guarda los chunks, la luz y los ticks.
- `mc-commands` ejecuta los comandos.
- `mc-registry` sirve registros, tags y recetas.
- `mc-network` solo codifica paquetes y mantiene la conexión.
- `mc-server` arranca el reloj, las conexiones y el guardado.
- Pruebas de sesión sin un socket real: romper, colocar, hambre, muerte y un tick.

### 9. Protocolo y operación que el cliente ya espera

- Compresión de paquetes: hecha (zlib desde 256 bytes, como vanilla). Pendiente: revisar el umbral y el nivel de compresión con clientes reales.
- Generación de vanilla, rendimiento: la superficie era el cuello (reevaluaba el clima por bloque); memoizando el bioma por celda 4x4x4 y las esquinas de interpolación, un chunk pasa de 2,7 s a 0,2 s y la entrada de 441 chunks de 1265 s a 146 s. La generación se reparte entre núcleos (8 generadores, Arc/Mutex para que sea Send): la entrada de 441 chunks baja a unos 45 s. Sigue lejos de ser rápida: el coste es CPU y ya usa los núcleos; faltaría construir los generadores una sola vez (hoy cuestan unos 5 s) y optimizar el trabajo por bloque.
- Generación de vanilla, etapas 1 a 4: la aleatoriedad, el ruido, el árbol de funciones de densidad, el evaluador del overworld, la elección de biomas multi-ruido y las reglas de superficie (`material_rule` + `material_condition`) están portadas. Ruido, densidad y biomas coinciden bit a bit con el servidor 26.3, con oráculos en Java 25. Las reglas de superficie cargan y resuelven el árbol completo del overworld; su evaluación aún no se ha verificado contra el oráculo. La generación de chunks por celdas (item 2) y su integración en el mundo (item 3) están hechas; falta optimizarla (hoy es por bloque).
- Cifrado y login online, cuando haya cuentas Mojang. El modo offline se queda.
- Paquete de marca, canales de plugin y paquetes personalizados.
- Reentrada a configuración.
- Paquetes de reglas de juego, recetas, borde, sonidos, eventos de nivel y datos de entidad de bloque.
- Metadatos de entidad genéricos. Hoy solo el objeto del suelo.
- Timeout de keepalive que expulsa al cliente colgado.
- Archivo de configuración: puerto, distancia, semilla, modo por defecto, motd y número de jugadores.
- Query y RCON.
- Registro de errores y un cierre que no corte un guardado.
- Integración continua con `cargo +1.97.0 test`. En este PC `stable` no trae `rustc`.

### 10. Compatibilidad nativa de versiones y ediciones

- [x] Crear `server.properties` con versión base, puerto, límite de jugadores e interruptores separados para compatibilidad Java y Bedrock. La selección del perfil ya llega al estado del servidor y al handshake; hoy solo hay perfil 26.3. Los interruptores de compatibilidad se rechazan al activarse mientras falten adaptadores.
- [x] Separar la versión base del servidor del catálogo de protocolos de clientes Java; el catálogo inicial cubre versiones estables 1.21 a 26.3.
- [x] Rechazar en el login, con un mensaje explícito, los protocolos Java conocidos que no tengan una ruta de traducción; el soporte de juego actual queda limitado al protocolo nativo 777 (26.3).
- [ ] Traductor nativo Java para clientes 1.21+: detectar el protocolo del cliente, decodificar su versión y mapear paquetes al modelo canónico de la versión elegida; codificar las respuestas en el protocolo del cliente.
- [ ] Mantener tablas de mapeo de registros, bloques, objetos, componentes, entidades, dimensiones y características por versión. Rechazar conexiones cuando no exista traducción segura.
- [ ] Puerta Bedrock nativa: aceptar conexiones Bedrock y traducir inicio de sesión, movimiento, inventario, mundo, entidades y chat hacia el mismo modelo canónico.
- [ ] Permitir elegir en `server.properties` cualquier versión que tenga perfil completo; la versión no se cambia a mitad del proceso.
- [ ] Probar cada adaptador con capturas/protocolos de cliente y pruebas de conexión, movimiento, inventario y bloques.

## Inventario de huecos

Si no está en “Ya está”, está aquí. Las fases de arriba dicen el orden. Esta lista dice el contenido.

### Red

- Compresión, cifrado, cookies y transferencia de servidor.
- Login online y sesión de Mojang.
- Paquete de recurso.
- Reconfiguración a mitad de juego.
- Chat firmado, acuse, sesión de chat y reporte.
- Autocompletado de comandos.
- Clic, cierre y botones de contenedor. Cambio de estado de una casilla.
- Usar el objeto de la mano. Soltar uno o soltar la pila. Cambiar con la mano secundaria.
- Atacar e interactuar con una entidad.
- Comando de jugador: agacharse, esprintar, empezar a saltar, dejar la montura.
- Entrada de movimiento del cliente, más allá de inferir el esprint por la velocidad.
- Aceptar el teletransporte que manda el servidor.
- Confirmación del lote de chunks para ajustar la distancia.
- Elegir objeto de un bloque o de una entidad.
- Libro de recetas y logros vistos.
- Modo creativo fuera de las nueve casillas de la barra.
- Espectador.
- Movimiento de vehículo.
- Golpe de puño y animación.
- Marca del servidor y canales de plugin.
- Diálogos y enlaces de servidor que añade esta generación.
- Estado de tick y paso de tick que el cliente 26.3 entiende.
- Borde del mundo, sonidos, partículas, eventos de nivel, vibraciones y entidades de bloque.
- Actualización de luz suelta, sin reenviar el chunk.
- Información de jugador después del alta: latencia, modo, nombre, piel.
- Muerte con el paquete de combate, además de poner la vida a cero.
- Daño, animación de herida y entidades eliminadas en grupo cuando haga falta.
- Ping de la lista de servidores con la latencia real. Hoy el estado es fijo.
- Límite de jugadores aplicado. Hoy la constante existe y no expulsa a nadie.
- Expulsar si el keepalive no vuelve.

### Mundo y simulación

- Generación que no sea un piso de piedra.
- Biomas distintos de la llanura.
- Cuevas, menas, árboles, estructuras, lagos y decoración.
- Luz de bloque y de cielo.
- Mapas de altura.
- Agua, lava y otros fluidos.
- Bloques que caen.
- Tick programado y tick aleatorio.
- Redstone y componentes.
- Fuego, explosiones y daño de área.
- Vecinos y formas de bloque que no sean un cubo completo.
- Entidades de bloque: cofre, horno, cartel, cabeza, campana, spawner.
- Clima que avanza y se guarda. Hoy es un paquete local.
- Hora que avanza y se guarda. Hoy solo cambia con `/time set` y se olvida al reiniciar.
- Dificultad guardada y anunciada a quien ya estaba dentro. Hoy vive en memoria y el paquete se lo queda quien ejecutó el comando.
- Reglas de juego.
- Borde y protección del spawn.
- Nether, End y portales.
- Varias dimensiones a la vez.
- Formato de región y semilla.
- Copia de seguridad y guardado atómico.
- Distancia de simulación distinta de la distancia de visión.

### Jugador

- Arrastrar pilas con el clic mantenido (clic rápido). Hoy el clic simple, el botón derecho, el mayús-clic, la tecla numérica y tirar ya funcionan, y recoger usa las 36 casillas.
- Beber pociones y cargar un arco o una ballesta.
- Durabilidad de las herramientas. La dureza y la velocidad de minado ya son reales; falta gastar la herramienta.
- Toque de seda y fortuna: las tablas ya los entienden; faltan los encantamientos en el objeto.
- Orientación al colocar.
- Ahogamiento, fuego, lava, asfixia, veneno y ataque.
- Armadura y protección.
- Efectos y pociones.
- Experiencia.
- Dormir, cama y ancla como punto de reaparición.
- Regla de juego para conservar el inventario al morir. Hoy siempre cae al suelo.
- Agacharse, nadar, escalar, gatear y élitros.
- Modo aventura y espectador.
- Atributos: velocidad, alcance, suerte, armadura.
- Hambre por nadar y por herir, no solo por correr, saltar y picar.
- Regeneración en pacífico. Hoy el pacífico solo congela el hambre.
- Operador y permisos por comando.
- Piel.
- Datos del jugador por uuid. Hoy la posición se archiva por nombre.

### Entidades

- Sonido al recoger el objeto. La caída, la fusión y el retraso ya están.
- Marcos, cuadros, soportes de armadura y orbes de experiencia.
- Vagonetas, barcas y animales montables.
- Proyectiles y perlas.
- Criaturas, ia, objetivos, cría y pánico.
- Aldeanos y gólems.
- Jefes: Wither y dragón, cuando existan el Nether y el End.
- Pasajeros, correa y entidad que transporta a otra.
- Spawn natural, luz de spawn y límite por tipo.
- Tablas de botín.

### Bloques con uso

- Cofre, cofre doble, cofre de ender, barril y shulker.
- Horno y variantes. Mesa de crafteo. Yunque. Encantamientos. Pociones. Herrería. Cartografía. Telar. Piedra de afilar. Mesa de flechas.
- Tolva, dispensador, soltador, compostador.
- Puerta, trampilla, valla, botón, palanca, placa, repetidor, comparador, polvo y pistón.
- Cama, ancla, cartel, libro y atril.
- Notas, caja de música y faro.
- Bloque de comandos.
- Spawner y estructuras de generación.

### Progresión y datos

- Recetas del jar 26.3 y desbloqueo.
- Logros y criterios.
- Estadísticas.
- Comercio.
- Componentes de objeto: nombre, encantamientos, daño, comida, bloque que coloca y datos de bloque.
- Funciones y datapacks de usuario, más allá de leer el data pack de vanilla para registros y tags.
- Tablas de botín de entidades y cofres (las de bloques ya están).

### Comandos que no existen

`/give`, `/clear`, `/item`, `/enchant`, `/effect`, `/xp`, `/gamemode` sobre otra persona, espectador y aventura, `/tp` a un jugador o con rotación, `/weather` con duración, `/time add` y `/time query`, `/gamerule`, `/difficulty` anunciada a todos, `/seed`, `/fill`, `/setblock`, `/clone`, `/summon`, `/kill`, `/ride`, `/data`, `/execute`, `/function`, `/schedule`, `/scoreboard`, `/team`, `/bossbar`, `/title`, `/tellraw`, `/msg`, `/kick`, `/ban`, `/pardon`, `/op`, `/deop`, `/whitelist`, `/save-all`, `/save-off`, `/stop`, `/reload`, `/datapack`, `/locate`, `/debug`.

Los comandos actuales no tienen permisos: cualquiera puede cambiar la hora, el clima, el modo y la dificultad.

### Arquitectura y calidad

- Mudar el juego fuera de `session.rs` hacia `mc-world`, `mc-commands`, `mc-registry` y `mc-progress`.
- Un tick testeable sin TCP.
- Pruebas de los bytes de los paquetes que aún no tienen test: clic de inventario, usar objeto, atacar, luz, metadatos genéricos.
- El cuadro de crates del `README.md` todavía dice que el juego está pendiente. El detalle vivo es este archivo.
- Configuración de puerto, semilla, motd, distancia y modo inicial.
- CI, registro y cierre limpio.
- Query, RCON y métricas.
- No subir la distancia de visión hasta medir los cuadros en el cliente de este PC.

## Qué no entra en el camino cercano

Mods de Bukkit, Fabric o Forge, ni un generador de mundo copiado byte a byte del de Mojang. Sí entran las traducciones nativas de protocolos Java y Bedrock descritas en la fase 10. La generación puede ser propia si el cliente recibe chunks válidos.
