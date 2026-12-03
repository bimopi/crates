# Ronda: fases 7 y 9 (multijugador de servidor, protocolo y operación)

Rama `feat/fases-7-9`. Lo que se hizo, dónde está y lo que queda. El estado general sigue en `ROADMAP.md` y `CONTINUAR.md` (no se tocaron).

## Comandos: el motor (`mc-commands`)

Port de Brigadier sin dependencias:

| Pieza | Archivo |
|---|---|
| Lector de la línea (`StringReader`) | `domain/reader.rs` |
| Árbol, lectura con retroceso, ejecución, autocompletado, uso para `/help` y cuerpo del paquete `Commands` | `application/dispatcher.rs` |
| Tipos de argumento con su id de `command_argument_type` (26.3) y sus propiedades | `domain/arguments.rs` |
| Selectores (`@a[distance=..5,gamemode=!creative]`, nombres, UUID) | `domain/selector.rs` |
| Coordenadas `~` y `^`, rotación, columnas | `domain/coordinates.rs` |
| Componentes JSON/SNBT para `/tellraw` y `/title` | `domain/component_parser.rs` |
| Texto con traducciones (`Text`) | `domain/text.rs` |
| Reglas de juego de 26.3 (nombres nuevos, `keep_inventory`) | `domain/gamerules.rs` |
| Ops, lista blanca y bloqueos (modelo) | `domain/access.rs` |
| Marcadores y equipos | `domain/scoreboard.rs` |
| Barras de jefe | `domain/bossbar.rs` |
| Textos en inglés para consola y RCON | `domain/lang.rs`, generado con `tools/gen_command_lang.py` |

Los mensajes van con claves de traducción de vanilla (`commands.gamemode.success.self`): el cliente los muestra en su idioma. La consola y RCON los ven en inglés, como el servidor oficial.

## Comandos de vanilla (`mc-network/src/application/commands/`)

Cada comando es una función sobre `CommandHost`; el mismo árbol sirve a la sesión de un jugador, a la consola y a RCON (`application/console.rs`). Lo que toca a otro jugador viaja como `PlayerOrder` por el `ServerHub` y lo aplica su sesión.

Hechos, con sus mensajes y niveles de vanilla:

- `chat.rs`: `/help`, `/list [uuids]`, `/say`, `/me`, `/msg` (`/tell`, `/w`), `/teammsg` (`/tm`), `/tellraw`, `/title` (title, subtitle, actionbar, times, clear, reset). Los selectores dentro de un mensaje se cambian por nombres si se tiene nivel 2.
- `player.rs`: `/gamemode` (los cuatro modos, sobre uno mismo u otros), `/defaultgamemode`, `/teleport` y `/tp` (a posición, a entidad, con rotación y con `facing`), `/give`, `/clear` (con objeto y máximo), `/kill` (jugadores y criaturas). Se conservan `/spawn` (nivel 0), `/block`, `/egg` y `/mobs` (nivel 2), que no son de vanilla.
- `world.rs`: `/time set|add|query`, `/weather` con duración, `/difficulty` (consulta y cambio anunciado a todos), `/gamerule` con las 58 reglas, `/seed`, `/setblock`, `/fill` (replace con filtro, keep, hollow, outline, destroy), `/clone` (replace, masked, force, move). El límite es la regla `max_block_modifications`.
- `admin.rs`: `/kick`, `/ban`, `/ban-ip`, `/banlist`, `/pardon`, `/pardon-ip`, `/op`, `/deop`, `/whitelist` (on, off, list, add, remove, reload), `/save-all [flush]`, `/save-off`, `/save-on`, `/stop`.
- `scores.rs`: `/scoreboard objectives` (list, add, remove, setdisplay, modify) y `players` (list, set, add, remove, reset, get, enable, operation); `/team` (list, add, remove, empty, join, leave, modify con todas las opciones).
- `bossbar.rs`: `/bossbar` add, remove, list, set (name, color, style, value, max, visible, players) y get.
- `hooks.rs`: `/effect`, `/xp` (`/experience`), `/enchant` y `/summon` con la sintaxis de vanilla. Llaman a `CommandHooks` (`ports/server_admin.rs`), que por defecto fallan con "todavía no está disponible". `/summon` ya invoca vaca, cerdo, oveja y gallina. **Para los otros agentes**: implementad `CommandHooks` y registradlo con `ServerHub::set_hooks`.

`/setblock`, `/fill` y `/clone` escriben con un solo candado, anuncian por sección (`SectionBlocksUpdate`) y recalculan la luz una vez por chunk (`commands/blocks.rs`, `apply_block_changes`).

## Permisos y listas

- `ops.json`, `whitelist.json`, `banned-players.json` y `banned-ips.json` con el formato de vanilla (`adapters/access_json.rs`). Se pueden copiar de un servidor oficial.
- Cada nodo lleva su nivel; el cliente recibe solo el árbol que puede usar y su nivel (`EntityEvent` 24–28). Al hacer o quitar operador se le reenvía.
- Login como `PlayerList.canPlayerLogin`: bloqueo (con motivo y caducidad), lista blanca, bloqueo de IP y servidor lleno (un op con `bypassesPlayerLimit` entra igual). Con `enforce-whitelist`, activar o recargar la lista echa a quien no esté.
- Protección del origen (`spawn-protection`, solo si hay algún op) y aventura/espectador no construyen.
- **Ojo**: los comandos ya exigen permisos. `/gamemode`, `/tp`, `/time`... piden nivel 2. Para probar: `op <nombre>` en la consola. La prueba ignorada `egg_e2e` manda `/gamemode creative`: su jugador tiene que ser operador.

## Multijugador

- Lista de jugadores con modo y latencia reales (`PlayerInfoUpdate` por acciones). La latencia se mide con el keepalive y se suaviza como vanilla.
- Lista de servidores: motd, hasta 12 jugadores de muestra (salvo `hide-online-players`) e icono `server-icon.png`.
- Chat de jugador separado del de sistema: `DisguisedChat` con el tipo `minecraft:chat` (lo viable sin firmas en modo offline). `ChatCommandSigned` se acepta como comando. Freno de spam (`disconnect.spam`) y caracteres ilegales.
- Entrar/salir con `multiplayer.player.joined/left` en amarillo. `ServerData` con el motd. Marca `vanilla` en la configuración y la marca del cliente se registra.
- Aventura y espectador: habilidades, sin construir, la tecla F3+F4 (`ChangeGameMode`) para nivel 2.
- Reglas que ya actúan: `advance_time`, `advance_weather`, `keep_inventory`, `send_command_feedback`, `log_admin_commands`, `max_block_modifications`, `player_movement_check`, `reduced_debug_info`, `immediate_respawn`. Se guardan en `world-gamerules.txt`.

## Anti-trampas (`application/multiplayer.rs`)

- Velocidad: más de 10 bloques por paquete es "moved too quickly" y se devuelve al jugador (se toleran hasta 5 tics atrasados).
- Alcance de rotura y colocación desde los ojos: 4,5 (5 en creativo) más 1 de margen.
- Alcance de golpe: `within_entity_reach` (3, 5 en creativo, margen 3) listo para el sistema de combate; esta fase no tiene ataques.

## Red y rendimiento

- Cada difusión es un `Arc<Outbound>`: el marco se comparte entre colas y la versión comprimida se calcula una vez (antes cada sesión descomprimía y recomprimía todo).
- Cambios de bloque, de sección y de luz solo llegan a quien tiene ese chunk (`codec/routing.rs`; el que lo cargue después lo recibe al día).
- El transporte TCP junta escrituras en un búfer de 64 KiB que sale antes de cada lectura.
- Ritmo de chunks como `PlayerChunkSender`: 9 por lote al entrar, luego lo que pida el cliente con `ChunkBatchReceived` y hasta 10 lotes sin confirmar. Mejora sobre vanilla: un lote sin confirmar en 10 s se da por recibido (un bot no se queda sin chunks).
- Textos NBT en UTF-8 modificado: un emoji ya no rompe un paquete.

## Operación (`mc-server`)

- `server.properties` con las claves de vanilla: `motd`, `level-seed` (número o `hashCode` de Java), `gamemode`, `difficulty` (se impone al arrancar, como `forceDifficulty`), `white-list`, `enforce-whitelist`, `op-permission-level`, `spawn-protection`, `hide-online-players`, `server-ip`, `enable-rcon`, `rcon.port`, `rcon.password`, `broadcast-*-to-ops`, `enable-query`, `query.port`, `player-movement-check`... Las que falten se añaden al final sin tocar el resto.
- `logs/latest.log`, rotado a `logs/<fecha>-<n>.log`; los pánicos quedan escritos. El panel de arranque se copia ahí sin color.
- Consola por la entrada estándar (nivel 4). Al abrir el puerto pinta un panel con la cara del creeper, `escuchando en host:puerto` y una línea por dimensión; después, cada línea lleva hora y etiqueta (`info`, `aviso`, `error`). `NO_COLOR` deja el texto plano. El detalle vivo está en `CONTINUAR.md`. RCON (`adapters/rcon.rs`, protocolo de Source, respuestas en trozos de 4 KiB).
- Query GameSpy4 por UDP (`adapters/query.rs`) con fichas que caducan a los 30 s.
- `/save-all` guarda al momento; `/save-off` para el guardado automático. `/stop` o Ctrl+C echan a todos con `multiplayer.disconnect.server_shutdown`, esperan hasta 10 s a que cada sesión guarde a su jugador y escriben el mundo y las reglas.

## Ids de paquete (26.3, verificados en `GameProtocols`)

Clientbound de juego (el `bundle` es el 0): BossEvent 0x09, ClearTitles 0x0e, CommandSuggestions 0x0f, Commands 0x10, CustomPayload 0x18, Disconnect 0x20, DisguisedChat 0x21, EntityEvent 0x22, PlayerInfoUpdate 0x47, ResetScore 0x50, SectionBlocksUpdate 0x56, ServerData 0x58, ActionBar 0x59, SetDisplayObjective 0x64, SetObjective 0x6c, SetPlayerTeam 0x6f, SetScore 0x70, Subtitle 0x72, Title 0x74, TitlesAnimation 0x75, SystemChat 0x7c. Serverbound: ChangeGameMode 0x05, ChatAck 0x06, ChatCommandSigned 0x08, ChunkBatchReceived 0x0b, ClientTickEnd 0x0d, CommandSuggestion 0x0f, CustomPayload 0x16 (0x02 en configuración).

## Cómo se prueba

```bash
cargo test -p mc-commands                 # motor, selectores, argumentos, listas
cargo test -p mc-network commands::       # cada comando con un anfitrión falso
cargo test -p mc-network adapters::       # RCON y Query en 127.0.0.1, JSON de listas
```

Prueba de humo hecha contra el binario en `127.0.0.1` (`server-ip=127.0.0.1`): estado con motd, RCON (`op`, `list`, `time`, `gamerule`), Query completo, login con marca, árbol de comandos y lista, `/gamemode creative` con respuesta traducible, autocompletado de `/gamem`, y `stop` por RCON que echa al jugador y guarda.

## Pendiente

- `view-distance` se lee pero no se aplica: la distancia sigue en `MAX_VIEW_DISTANCE`.
- `online-mode=true` avisa y sigue en offline (no hay cifrado ni sesión de Mojang). Sin claves de chat no hay `PlayerChat` firmado; el chat va como `DisguisedChat`.
- El movimiento de jugadores y criaturas no se filtra por distancia: sin seguimiento de entidades por jugador, un movimiento relativo perdido dejaría la entidad desplazada. Haría falta un rastreador de entidades (`ChunkMap.TrackedEntity`).
- Selectores: `nbt`, `scores`, `advancements` y `predicate` se aceptan pero no filtran. `@e` ve jugadores y las criaturas que existen.
- `/item`, `/data`, `/execute`, `/function`, `/schedule`, `/ride`, `/locate`, `/reload`, `/datapack`, `/debug`, `/setworldspawn`, `/spawnpoint`, `/worldborder` no existen (dependen de otros sistemas).
- Las barras de jefe, marcadores y equipos viven en memoria: se pierden al reiniciar.
- Comprobación de "moved wrongly" más fina que la colisión actual, y velocidad esperada según el movimiento real.
