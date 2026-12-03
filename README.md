# Crate: servidor de Minecraft en Rust (arquitectura hexagonal)

Lo que falta, en orden, está en [ROADMAP.md](ROADMAP.md). Para retomar el trabajo, empieza por [CONTINUAR.md](CONTINUAR.md). El mundo avanza a 20 ticks por segundo: el jugador no atraviesa bloques, los objetos del suelo caen y la caída hace daño.

Workspace de Cargo con un crate por contexto. Cada crate tiene las mismas capas:

```
src/
├── domain/       # tipos puros del juego (sin dependencias externas)
├── ports/        # traits: lo que el núcleo necesita del exterior
├── application/  # casos de uso que combinan dominio y puertos
└── adapters/     # implementaciones concretas de los puertos (red, disco, memoria...)
```

Regla: `domain` no conoce a nadie; `application` solo usa `domain` y `ports`; `adapters` implementa `ports`.

## Crates

| Crate | Paquetes Java de origen | Archivos `.java` | Estado |
|---|---|---|---|
| `mc-shared` | `core`, `util`, `nbt` | 901 | Identifier (ResourceLocation) |
| `mc-world` | `world` | 2.715 | BlockPos, BlockStore, adaptador en memoria |
| `mc-network` | `network` | 416 | Handshake, status, ping, login offline y configuración sobre TCP (juego pendiente) |
| `mc-commands` | `commands` | 124 | Command, CommandDispatcher |
| `mc-registry` | `data`, `tags`, `resources`, `references`, `sounds` | 226 | Tag, TagRegistry, registro de objetos de 26.3 (id ↔ nombre) |
| `mc-loot` | `world.level.storage.loot` | 194 | Tablas de botín de vanilla: carga del data pack, condiciones, modificadores y tiradas |
| `mc-progress` | `advancements`, `stats`, `recipebook` | 128 | Advancement, ProgressService |
| `mc-server` | `server`, `gametest`, `gizmos`, `locale` | 498 | Binario: punto de ensamblaje |

Pendiente de asignar: `gametest` y `gizmos` (se decidirán cuando lleguemos a ellos).

## Comandos

```powershell
cargo +1.97.0 check          # compilar todo
cargo +1.97.0 test           # tests unitarios
cargo +1.97.0 run --release -p mc-server
```

Al abrir el puerto sale un panel: cara del creeper, `escuchando en host:puerto` y una línea por dimensión. `NO_COLOR` apaga el color. Lo mismo, sin códigos, queda en `logs/latest.log`. Cómo retomarlo está en [CONTINUAR.md](CONTINUAR.md).

El primer arranque crea `server.properties` si no existe. `server-version` elige la versión base compilada; ahora solo está disponible `26.3`. `server-port` y `max-players` configuran el puerto y el límite anunciado. Para jugar, hoy solo se admite Java 26.3 (protocolo 777): aunque el catálogo reconoce los protocolos Java estables 767–776 (1.21 a 26.2), todavía no hay traducción para ellos y el login los rechaza con un mensaje explícito. `enable-java-compatibility` y `enable-bedrock-compatibility` deben quedarse en `false`; activarlas informa que los adaptadores todavía no están disponibles.

Con `mc-server` corriendo, el servidor escucha en el puerto `25565`. Desde el cliente de Minecraft 26.3 oficial puedes añadirlo como `localhost` (modo offline, sin autenticación de Mojang).

Progreso de la conexión:
- **Status y ping**: se ven en la lista de servidores.
- **Login offline**: el cliente entra y recibe su perfil.
- **Configuración**: el servidor sincroniza los registros desde los JSON de `server/minecraft-26.3/data/minecraft` (32 registros, 432 entradas) y envía los tags.
- **Juego**: el cliente entra a un mundo plano (suelo de piedra en y=63, aire arriba). Ve 5×5 chunks alrededor de donde aparece. Al caminar o usar `/tp`, esa ventana se mueve: se generan los chunks nuevos con el mismo suelo y se olvidan los que quedan fuera. Los bloques de `world-overrides.txt` se respetan en cualquier chunk. Mandamos login de juego, evento de carga, chunks con luz, posición del jugador y keepalive cada 10 segundos.
- **Bloques**: en creativo se rompen al instante y colocar no gasta el objeto. En supervivencia el tiempo depende de la dureza del bloque y de la herramienta: con la mano la piedra tarda unos 7 segundos y la obsidiana no se puede; con un pico de diamante la piedra cae en un cuarto de segundo y la obsidiana en unos 9. El bloque solo suelta su objeto si la herramienta es la correcta y del nivel suficiente. La roca madre no se rompe. El objeto se recoge al pasar cerca, en cualquier casilla libre del inventario. Colocar gasta uno. Los cambios se difunden a todos y se guardan en `world-overrides.txt`. Un bloque que ya estaba así no se reescribe.
- **Inventario**: el jugador tiene las 36 casillas, la armadura y la mano secundaria, más el objeto del cursor. El clic del contenedor funciona: coger, soltar, apilar, partir con el botón derecho, mayús-clic, tecla numérica, tirar al suelo y clonar en creativo. La casilla seleccionada es la que se coloca. En creativo, cualquier objeto se puede poner en cualquier casilla con su estado por defecto. Al colocar, la cara pulsada decide la orientación: los troncos y los pilares cogen el eje, las escaleras, las losas y los hornos eligen su mitad o su frente según el jugador y la cara, y las antorchas van de pie o de pared. Los demás jugadores ven tu armadura y tu mano secundaria. Al morir, el inventario cae al suelo. El archivo `world-overrides.txt` no se reescribe: los bloques ya guardados siguen igual.
- **Bloques a elección**: `/block <nombre>` selecciona ese bloque en la barra si ya está, o lo pone en la casilla que llevas en la mano. Usa `/block` sin argumento para ver la lista.
- **Partida guardada**: al salir se guarda en `players.txt` la posición, el modo, la vida, el hambre y el inventario de cada jugador; al volver, aparece donde lo dejó con todo recuperado. Cada jugador se guarda también cada 2 segundos, y Ctrl+C guarda el mundo antes de salir. El mundo guarda en `world-overrides.txt` la hora, la dificultad y el clima, además de los bloques cambiados. Los dos archivos se escriben en un temporal y se renombran, así que un cierre a medias no los vacía; y los formatos viejos se siguen leyendo.
- **Jugadores entre sí**: cada jugador ve a los demás moverse de forma continua, con el giro de la cabeza, y ve el bloque que llevan en la mano. Al entrar o salir se registran o retiran correctamente. La piel es la por defecto (no se envían texturas).
- **Chat**: los mensajes se difunden a todos los jugadores conectados, con avisos de entrada y salida. Los mensajes se muestran como chat del sistema (no hay chat firmado). - **Comandos**: `/help`, `/spawn`, `/list`, `/say <texto>`, `/me <acción>`, `/tp <x> <y> <z>`, `/gamemode <survival|creative>`, `/weather <clear|rain|thunder>`, `/difficulty <peaceful|easy|normal|hard>` , `/time set <day|noon|night|midnight|n>` y `/block <nombre>`. La respuesta aparece como chat del sistema.
- **Habilidades**: en creativo el jugador es invulnerable, construye al instante y puede volar (doble salto en el aire). El servidor confirma el estado de vuelo.
- **Supervivencia**: `/gamemode survival` muestra vida y hambre. Correr, saltar y picar gastan saturación y luego comida. Sin comida, en normal la vida baja hasta medio corazón; en difícil puede matar. La comida se come con el clic derecho y, tras el segundo y medio de vanilla, sube hambre y saturación y gasta un objeto; las comidas que siempre se pueden comer funcionan con el hambre llena. Al morir, reaparecer devuelve la vida llena en el punto de aparición. En pacífico no baja el hambre. Los objetos del suelo desaparecen a los cinco minutos y no se guardan en el mundo.

El servidor busca los datos de la versión elegida en `../server/minecraft-<versión>/data/minecraft` (ejecutado desde `Crate`), luego en `data/minecraft` dentro del repositorio. `MC_DATA_DIR` permite indicar una ruta explícita.

Nota: en este PC el toolchain `stable` no tiene `rustc` instalado, por eso se usa `+1.97.0`.

## Cómo portar un paquete

1. Pasar los tipos puros del paquete Java a `domain/` (un archivo por tipo).
2. Identificar lo que el paquete necesita del exterior (disco, red, reloj) y definirlo como trait en `ports/`.
3. Escribir la lógica en `application/` usando solo esos traits.
4. Implementar los adaptadores en `adapters/` y conectarlos en `mc-server/src/main.rs`.
