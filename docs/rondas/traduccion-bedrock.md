# Traducción Bedrock 26.62 → sesión Java 26.3

Encargo para el siguiente agente. El teléfono **ya se conecta** y la sesión ya se traduce hasta el cofre. No hay que rehacer el transporte ni el `Login`. Lo que falta del combate son las animaciones de daño y la barra de hambre.

La sesión (`mc-network`) solo habla Java 26.3, protocolo 777. El cliente Bedrock 26.62 habla el protocolo **2225** sobre NetherNet. El módulo nuevo se pone entre los dos, igual que `TranslatingTransport` se pone entre un Java 26.2 y la misma sesión.

## Qué ya está y no se toca

Comprobado con un móvil 26.62 en la LAN (`192.168.1.23:19132`):

- `enable-bedrock-compatibility=true` abre las dos puertas en `bedrock-port` (19132).
- UDP: RakNet (`BedrockGateway` en `crates/mc-bedrock/src/adapters/udp.rs`). Los clientes anteriores a la 26.60 siguen por aquí.
- TCP: NetherNet (`NetherNetGateway` en `adapters/nethernet.rs`). `GET /v1/join` anuncia protocolo 2225 y versión `1.26.62`. `POST /v1/join/<id>` negocia WebRTC. El juego va en mensajes sin el byte `0xFE`.
- `RequestNetworkSettings` → `NetworkSettings` (zlib, umbral 256). Protocolos menores que `MIN_BEDROCK_PROTOCOL` (649) reciben `PlayStatus` de cliente viejo.
- `Login` se lee con `parse_login` (nombre del JWT, sin verificar la firma). NetherNet no cierra: arranca la sesión Java. La consola escribe `Bedrock: <nombre> (protocolo N) conectó; arrancando la sesión`.

No cambies RakNet, el handshake WebRTC, `server.properties` ni el anuncio 2225. Un cliente 26.60, 26.61 o 26.62 usa el mismo protocolo. Uno más nuevo, con otro número, se rechaza: no adivines un protocolo.

## Objetivo

Un jugador Bedrock 26.62 entra al overworld que ya genera el servidor, camina, ve el terreno, rompe y coloca un bloque, y un cliente Java en el mismo mundo ve ese cambio. Al revés también: un bloque que pone el Java le llega al Bedrock.

Eso ya está en el puente, y además el inventario, el modo real (supervivencia por defecto), la vida, las nueve criaturas de tierra, los objetos tirados, el golpe y los cofres. Esta pasada no ha usado un teléfono: las pruebas son de `mc-bedrock`.

## Cómo se enchufa

`Session::new(...).run()` (`crates/mc-network/src/application/session/mod.rs`, montada en `crates/mc-server/src/main.rs` al aceptar el TCP de Java) habla con un `Transport` (`crates/mc-network/src/ports/transport.rs`):

- `read` devuelve bytes de **entrada Java** (marcos con longitud VarInt; con compresión desde `LoginCompression`).
- `write_all` recibe bytes de **salida Java**. `Session::send` codifica con `encode_clientbound` y enmarca con `frame::encode` o `frame::encode_compressed`.

El traductor Bedrock es otro `Transport`. La sesión no sabe que el cliente es Bedrock. No copies la simulación a `mc-bedrock`.

```text
NetherNet (mensajes ya reensamblados)
        │  decode_packets(..., prefixed = false)
        ▼
BedrockBridge::read  ──bytes Java 26.3──►  Session::run
BedrockBridge::write_all ◄──bytes Java 26.3── Session::send
        │  encode_packets(..., prefixed = false)
        ▼
NetherNet
```

`adapters/nethernet.rs`, función `session`: en `LOGIN` **no** envíes `disconnect` ni cierres el stream. Arranca un hilo con `Session::run` y un `BedrockBridge` sujeto a ese stream. El hilo de Tokio sigue leyendo y escribiendo el `NetherNetStream`; el hilo de la sesión bloquea en `Transport::read`. Únelos con dos canales. `peer_address` devuelve la IP del teléfono si NetherNet la conoce; si no, `None`.

El login Java hay que **inventarlo** a partir del `Login` de Bedrock, porque la sesión espera este orden (`decode_serverbound`):

1. `Intention` con protocolo 777 e intención de jugar.
2. `LoginHello` con el nombre de `parse_login` y un UUID estable derivado de ese nombre (el mismo nombre siempre el mismo UUID, para que `player-progress/<nombre>.txt` coincida con Java).
3. `LoginAcknowledged`.
4. `ConfigSelectKnownPacks` con el pack `minecraft` / `core` que la sesión ya acepta en Java.
5. `ConfigFinish`.
6. `ClientInformation` con la distancia de visión que anuncia el cliente, o 8 si no manda ninguna.

Esos seis paquetes salen de `BedrockBridge::read` como marcos Java, en ese orden, antes de cualquier movimiento. La sesión responde `LoginFinished`, registros, `FinishConfiguration`, `PlayLogin`, chunks y posición. El puente se traga los de configuración que Bedrock no tiene y traduce los de juego.

## Funciones que hay que crear

Todas en `mc-bedrock`, salvo el decodificador de salida Java, que vive junto al codificador que ya existe.

### Puente

`crates/mc-bedrock/src/adapters/bridge.rs`

```rust
pub struct BedrockBridge { /* canales, estado de la fase, compresión Java */ }

impl mc_network::ports::Transport for BedrockBridge {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<Received>;
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn peer_address(&self) -> Option<String>;
}

/// Lo llama el hilo de Tokio con cada mensaje de juego ya reensamblado.
pub fn push_bedrock(&self, message: &[u8]);

/// Lo llama `write_all` por dentro. No es pública si `write_all` basta.
fn java_frame_to_bedrock(frame: &[u8], state: &mut BridgeState) -> Vec<Vec<u8>>;
fn bedrock_batch_to_java(payload: &[u8], state: &mut BridgeState) -> Vec<u8>;
```

`read` usa `frame::decode` hasta que vea el `LoginCompression` que escribe la sesión, y `frame::decode_compressed` a partir de ahí. No reimplementes el marco Java.

### Traducción de un paquete

`crates/mc-bedrock/src/application/translate.rs`

```rust
/// Un paquete Java ya decodificado (id VarInt + cuerpo) hacia lotes Bedrock sin `0xFE`.
pub fn to_bedrock(java_id: i32, body: &[u8], state: &mut PlayState) -> Result<Vec<GamePacket>, TranslateError>;

/// Un paquete Bedrock (id de 10 bits + cuerpo) hacia uno o varios marcos Java sin comprimir.
pub fn to_java(packet: &GamePacket, state: &mut PlayState) -> Result<Vec<Vec<u8>>, TranslateError>;
```

`PlayState` guarda: fase (configuración o juego), id de entidad que mandó `PlayLogin`, dimensión, posición y rotación últimas, si la compresión Java ya está activa, y la tabla de bloques. Los paquetes Java de configuración (`LoginFinished`, `RegistryData`, `UpdateTags`, `EnabledFeatures`, `SelectKnownPacks`, `FinishConfiguration`, `LoginCompression`) devuelven `Vec::new()` y solo actualizan el estado. `LoginCompression` enciende el flag. No los reenvíes.

No hay `decode_clientbound`. Hay que añadirlo en `crates/mc-network/src/application/codec/packet/decode.rs`, al lado de `decode_serverbound`, solo para los ids que esta tabla traduce. Prueba de ida y vuelta: `encode_clientbound` y luego `decode_clientbound` devuelve el mismo valor. Los ids son los que escribe `encode_clientbound` (el primero de cada brazo). No los copies a mano en `mc-bedrock`: llama al decodificador.

### Bloques

`crates/mc-bedrock/src/domain/blocks.rs`

```rust
pub struct BlockMap { /* java state id -> nombre bedrock + estados, y el hash de runtime */ }

/// `states` es el vector de `WorldState::chunk_block_states`: secciones de 4096, y de -64 a 319 en el overworld.
pub fn subchunks(states: &[i32], map: &BlockMap) -> Vec<Vec<u8>>;

pub fn runtime_id(java_state: i32, map: &BlockMap) -> u32;
```

`WorldState::chunk_block_states` (`domain/world_state/blocks.rs`) devuelve ids de estado Java de 26.3 (35723 estados, aire incluido). Bedrock 2225 no quiere ese número: quiere el runtime id del estado con el mismo nombre y las mismas propiedades (`minecraft:oak_log` con `axis=y`, no el índice de la paleta Java).

Genera la tabla con un binario en `tools/`, a partir de los estados del data pack en `original/src/data/minecraft` y de la lista de estados de Bedrock 1.26.62 publicada por Mojang (esquemas del protocolo 2225). Un estado Java sin pareja se escribe como piedra y se cuenta en el registro una sola vez por nombre, no una vez por bloque. No hardcodees los 35723 números en el fuente.

`codec/chunk.rs` `write_chunk` es el formato Java (paleta, mapas de altura, luz). No lo reutilices como paquete Bedrock. Sí reutilices el vector de estados y la luz (`ChunkLight`) como entrada. La luz Bedrock puede ir en el subchunk o en un `UpdateSubChunkBlocks` posterior; el primer corte puede mandar luz de cielo 15 al aire y 0 al sólido si el formato completo de luz se atasca. Anótalo en el registro al arrancar el puente, no lo dejes en silencio.

### Paquetes Bedrock de salida

`crates/mc-bedrock/src/application/play.rs`. Cada función devuelve un `GamePacket` (id de 10 bits + cuerpo), que `encode_packets(..., compressed, false)` mete en el mensaje NetherNet.

| Función | Paquete Bedrock | Sale del Java |
|---|---|---|
| `network_settings` | ya existe en `game.rs` | no sale de Java; ya se manda |
| `play_status(i32)` | ya existe | éxito de login (`0`) justo después del `Login` Bedrock, antes de los paquetes de recursos |
| `resource_packs_info()` | sin packs, sin scripts | se manda una vez, al pasar `FinishConfiguration` |
| `resource_pack_stack()` | pila vacía | a continuación |
| `start_game(info: &StartInfo)` | `StartGame` | `ClientboundPacket::PlayLogin` y `PlayerPosition` |
| `level_chunk(x, z, states, biomes)` | `LevelChunk` | `LevelChunkWithLight` |
| `update_block(pos, state)` | `UpdateBlock` | `BlockUpdate` |
| `move_player(id, pos, rot, mode)` | `MovePlayer` | `PlayerPosition` (teletransporte, modo teletransporte) y el movimiento de otras entidades |
| `add_entity(...)` | `AddActor` o `AddPlayer` | `AddEntity`, `AddPlayerEntity` |
| `remove_entities(ids)` | `RemoveActor` | `RemoveEntities` |
| `inventory_content(window, slots)` | `InventoryContent` | `SetContainerContent`, `SetPlayerInventory` |
| `disconnect(message)` | ya existe | `PlayDisconnect` |

`StartInfo` lleva solo lo que el 2225 exige para no quedarse en la pantalla de carga: id de entidad de `PlayLogin`, modo de juego, posición del `PlayerPosition` (guárdalo: a menudo llega justo después), dimensión overworld, semilla, generador infinito, el nombre del nivel, dificultad, posición de aparición, tiempo (`SetTime` si ya llegó; si no, 0), y las reglas de movimiento que el cliente 26.62 acepta por defecto (autoritativo el servidor). Los campos salen del esquema público del protocolo 2225, no de un volcado del ejecutable.

Hasta que no se hayan mandado `play_status(0)`, los dos paquetes de recursos y `start_game`, no mandes chunks. Guárdalos en `PlayState` y vacíalos justo después de `start_game`.

### Paquetes Bedrock de entrada

| Función | Llega de Bedrock | Se convierte en |
|---|---|---|
| `player_auth_input(body)` | `PlayerAuthInput` (el 26.62 manda este, no el `MovePlayer` viejo) | `ServerboundPacket::MovePlayer` con posición, rotación y `on_ground` |
| `request_chunk_radius(body)` | `RequestChunkRadius` | `ClientInformation` si aún no se mandó; si ya, se ignora el radio (la sesión ya eligió el suyo) y se responde `ChunkRadiusUpdated` con el radio de la sesión |
| `player_action(body)` | `PlayerAction` empezar, parar o romper | `ServerboundPacket::PlayerAction` con la misma posición de bloque. El `sequence` Java se incrementa en el puente y se confirma solo: la sesión manda `BlockChangedAck`, que el puente no reenvía |
| `inventory_transaction(body)` | colocar bloque | `UseItemOn` con posición, cara y `hit_y` |
| `command_request(body)` | chat que empieza por `/` | `ChatCommand` sin la barra |
| `text(body)` | chat | `Chat` |
| `interact(body)` | mirada (acción 4) | se ignora |
| transacción 3, acción Attack | golpe a un actor | `Combat::Attack` con el runtime id |
| `ItemStackRequest` (147) | tomar, dejar o intercambiar en el cofre abierto | `ContainerClick` de esa ventana. La respuesta `ItemStackResponse` sale al teléfono |
| `ContainerClose` (47) | cerrar el cofre | `ContainerClose` Java, y la respuesta Bedrock con tipo −9 |

Lo que no esté en la tabla se ignora y se cuenta (`traducción: N paquetes Bedrock ignorados` una vez al desconectar, con los ids). No cierres la sesión por un paquete desconocido. Un `ItemStackRequest` sin cofre abierto se cuenta igual: no es un movimiento de inventario suelto.

## Orden de implementación

Las oleadas 1 a 7 están en el código y cubiertas por pruebas de `mc-bedrock`, salvo que ningún teléfono las ha repetido. Lo que queda del combate son las animaciones de daño y la barra de hambre.

1. **Entrar y mirar.** Hecho: `play_status(0)`, recursos vacíos y `StartGame` con el modo de la sesión.
2. **Terreno.** Hecho: `LevelChunkWithLight` → subchunks con runtime ids de Bedrock. `BlockUpdate` → `update_block`.
3. **Moverse y editar.** Hecho: `PlayerAuthInput` → `MovePlayer`. Romper y colocar → `PlayerAction` y `UseItemOn`. En creativo, elegir un objeto también llena la mano Java.
4. **Inventario.** Hecho: `SetContainerContent` y `SetContainerSlot` → `InventoryContent` (ventana 0, armadura 120, mano secundaria 119) con los ids de `items_2225.bin`. `MobEquipment` elige la ranura Java.
5. **Otros jugadores y criaturas.** Hecho para jugadores, las nueve criaturas de tierra, bloques que caen, dinamita y objetos tirados (`AddItemActor` cuando llega `SetItemEntity`). Un tipo desconocido no se muestra.
6. **Chat y vida.** Hecho: `SystemChat`, `Chat`, `SetHealth` y `SetTime`. La barra de hambre no se traduce.
7. **Contenedores.** Hecho para el cofre (también el doble, el barril y el de ender, que Java abre como menú genérico): `OpenScreen` y el contenido salen como `ContainerOpen` (tipo 0, actor −1) e `InventoryContent` de esa ventana. La posición es el último bloque que el teléfono usó, porque el `BlockEvent` de la tapa no vuelve a quien abre. `ItemStackRequest` de tomar, dejar o intercambiar se vuelve `ContainerClick`, y al cerrar se contesta con tipo −9. Las animaciones de daño y la barra de hambre siguen fuera. Una mesa de trabajo no abre esta ventana.

## Qué no hacer

- No reescribas `Session`, el generador, ni el codec Java, salvo `decode_clientbound` y sus pruebas.
- No dependas de `valentine` ni de `jolyne`. Leer el orden de campos en `work/axolotl-upstream` vale; copiar el crate, no. Los campos que mandes tienen que coincidir con el esquema público 2225.
- No abras otro puerto. NetherNet sigue en el TCP `bedrock-port` y el juego en el UDP que ya negocia el listener.
- No verifiques la cuenta de Microsoft. El servidor está en `online-mode=false`.
- No traduzcas el resto de `Progression` ni el `Server(...)` de marcadores, equipos y títulos. El cofre sí: `OpenScreen`, el contenido, la casilla, el cierre y el `BlockEvent` de la tapa. Lo demás se ignora, como el traductor Java ignora lo que no sabe.
- No cambies el formato de `region/`, `player-progress/` ni `players.txt`.

## Pruebas

En `mc-bedrock`, sin teléfono:

- Un lote de `RequestNetworkSettings` y `Login` ya no produce `Disconnect`. Produce `PlayStatus` de éxito.
- `to_java` de un `PlayerAuthInput` con una posición conocida produce un marco cuyo `decode_serverbound` es `MovePlayer` con esa posición.
- `to_bedrock` de un `BlockUpdate` de piedra produce un `UpdateBlock` con el runtime id de la tabla, no con el id Java.
- `subchunks` de una sección de 4096 aires es un subchunk de un solo tipo. Una sección con un bloque en el índice 0 pone ese bloque en (0,0,0) de la sección y el resto aire.
- El puente, con un `Transport` de mentira que escribe un `LevelChunkWithLight` de 16×16 de piedra en y = -64, entrega un `LevelChunk` cuyo primer subchunk decodifica piedra.

`cargo test -p mc-bedrock --lib` (59 pruebas) y `cargo check -p mc-server` pasan. Esta pasada no ha usado un teléfono.

Con el teléfono, cuando se quiera repetir la prueba de verdad: mismo Wi-Fi, `192.168.1.23`, puerto `19132`, cuenta iniciada. Tiene que caminar sobre el terreno generado, llevar un bloque en la mano y dejarlo de forma que un Java lo vea. Si el móvil vuelve a decir Terracota, el fallo es de transporte y no de la traducción: la consola no habrá escrito `Bedrock: <nombre> conectó`.
