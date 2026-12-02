# Fases 8 y 10: compatibilidad de versiones y ediciones

Notas de la ronda. No sustituyen a `ROADMAP.md` ni a `CONTINUAR.md`.

## Qué hay

### Traductor Java (`crates/mc-protocol-java`)

Un `Transport` (`TranslatingTransport`) que envuelve al TCP. La sesión de `mc-network` no cambia y sigue hablando solo 26.3 (777). El traductor:

1. Lee el handshake (siempre sin comprimir).
   - 777, o `enable-java-compatibility=false`: deja pasar los bytes tal cual. La sesión rechaza como antes los protocolos que no son el suyo.
   - 776 (26.2) o 775 (26.1–26.1.2) con la compatibilidad encendida: traduce. Le dice a la sesión que el cliente es 777.
   - Otro protocolo Java con la compatibilidad encendida e intención de login: corta él mismo con un mensaje que nombra la versión del cliente y dice qué versiones entran.
2. Sigue la compresión como la sesión: se activa con el `LOGIN_COMPRESSION` del servidor, en los dos sentidos.
3. Traduce paquete a paquete por nombre (`domain/packet_names.rs`). Lo que no tiene traducción segura se descarta. Al cerrar la conexión se escribe en el registro qué paquetes se descartaron.

Cambios que se traducen, de 26.3 a 26.2:

- Ids de juego: 26.3 añade `ADD_TRANSIENT_BLOCK`, `POST_EFFECTS` y `SWING_ANIMATION` hacia el cliente, y `PUNCH` hacia el servidor, que sustituye a `SWING`. `SPECTATE_ENTITY` pasa a ser `SPECTATOR_ACTION`. En configuración, 26.3 añade `POST_EFFECTS`.
- `MOVE_ENTITY_POS`, `MOVE_ENTITY_POS_ROT` y `MOVE_ENTITY_ROT`: en 26.3 llevan banderas, pasos de interpolación y el `on_ground` delante del giro. En 26.2 van como antes.
- `ENTITY_POSITION_SYNC`: en 26.3 lleva pasos e interpolación. 26.2 lleva la velocidad, que se manda a cero.
- `LOGIN` y `RESPAWN`: en 26.3 el modo de juego es VarInt y el modo anterior es un VarInt opcional. En 26.2 los dos son bytes (-1 si no hay anterior). También se traduce el id del tipo de dimensión.
- `ANIMATE`: los números de acción cambian, y el golpe de brazo de 26.3 (`SWING_ANIMATION`) se convierte en `ANIMATE` 0 o 3.
- Máscaras de luz de los chunks y de `LIGHT_UPDATE`: en 26.3 son `BitSet` de bytes. En 26.2 son arrays de longs.
- `ACCEPT_TELEPORTATION`: el cliente 26.3 repite la posición confirmada. Se rellena con la del `PLAYER_POSITION` que se mandó con ese id.
- `PLAYER_ACTION`: 26.3 metió `CHANGE_DESTROY_DIRECTION` en el 1, así que se suma 1 desde el 1.

Cambios que se traducen, de 26.2 a 26.1:

- `LOGIN` no lleva el booleano que 26.2 añadió tras el nivel del mar.
- `LOGIN_FINISHED` no lleva el id de sesión.

Ids remapeados por versión, con tablas generadas:

- estados de bloque: en chunks (con la paleta rehecha y los bits globales del cliente), `BLOCK_UPDATE`, `SECTION_BLOCKS_UPDATE`, bloques que caen, evento 2001 y datos de entidad;
- bloques (`BLOCK_EVENT` y tags);
- objetos: en inventario, cursor, equipo y datos de entidad, y de vuelta en creativo y en `CONTAINER_CLICK`;
- entidades;
- sonidos;
- menús;
- atributos;
- chat de jugador (`DISGUISED_CHAT`): el mensaje, el nombre y el destinatario pasan tal cual. El tipo es un índice de `minecraft:chat_type` (el del paquete es ese índice más uno). Se traduce con el mapa del registro; si el cliente no tiene esa entrada, el paquete no se manda. Un tipo escrito dentro del paquete tampoco. El id del paquete coincide en 26.1, 26.2 y 26.3.
- árbol de comandos (`COMMANDS`, id `0x10` en las tres versiones): la forma del nodo no cambia. El id del tipo de argumento no sale de un registro sincronizado; es la tabla estática de `argument_types.rs` (el orden de `ArgumentTypeInfos` y de `argumenttypes` en ViaVersion). Los tipos hasta `loot_modifier` conservan el número. `uuid` es 61 en 26.3 y 56 en 26.2 y 26.1. `team_color` sigue en 16 (en 26.1 el registro se llama `color`). Los cinco que solo tiene 26.3 (`context_float_provider`, `context_int_provider`, `slot_source`, `feature`, `swing_animation`) se escriben como `brigadier:string` entrecomillado, con el VarInt de modo que el cliente espera. Un id que no está en las 62 entradas tira el paquete entero. Las sugerencias (`COMMAND_SUGGESTIONS`) siguen sin traducirse.

Registros sincronizados:

- Se le manda al cliente su lista exacta de entradas.
- Los registros que no conoce no se mandan: `block_transformer`, `worldgen/block_state_provider` y `decorated_pot_pattern` (este solo se sincroniza desde 26.3), y `sulfur_cube_archetype` para 26.1.
- Se guarda cómo cae cada índice del servidor en la lista del cliente. Eso traduce los biomas de los chunks (un bioma que el cliente no tiene se ve como `plains`), el tipo de dimensión, el tipo de chat y los tags.
- `SELECT_KNOWN_PACKS` ofrece `minecraft:core` en cada versión de parche del cliente (26.1, 26.1.1, 26.1.2). La respuesta del cliente se convierte en la de 26.3, que es lo que exige la sesión.
- La respuesta de estado pone el protocolo del cliente, para que la lista de servidores no marque el servidor como incompatible.

Lo que se descarta a propósito porque lleva ids o formatos que no se traducen todavía:

- recetas, partículas y explosiones;
- entidades de bloque, que se quitan del chunk;
- mapas y comercios;
- objetos con componentes (el paquete entero);
- datos de entidad de tipos complejos;
- los paquetes nuevos de 26.3.

El chat de jugador y el árbol de comandos sí se mandan, y ya se traducen. El resto de esa lista sigue sin traducción.

Tablas: las genera `tools/gen_java_protocol_tables.py` en `crates/mc-protocol-java/src/domain/generated/v77x.rs`. Están comprimidas en tramos.

Fuentes, todas datos de hechos y nada de código copiado:

- ViaVersion/Mappings: `mappings/mapping-<versión>.json`, y las reglas para bajar de versión de `mappings/diff/mapping-<nueva>to<vieja>.json`, incluida `materials` (poplar → birch).
- misode/mcmeta, etiquetas `<versión>-summary`, archivo `registries/data.min.json`. Las entradas de 26.3 coinciden con `data/minecraft`.
- Los cambios de campos y el orden de los paquetes salen de leer `protocols/v26_1to26_2` y `v26_2to26_3` de ViaVersion: `Protocol26_*`, `EntityPacketRewriter26_*`, `BlockItemPacketRewriter26_3` y los enums `Clientbound/ServerboundPackets26_1/26_3`. Los ids de 26.3 de esas tablas coinciden con los que ya escribe el códec de `mc-network`.

Pruebas:

- `mc-protocol-java`: 29 unitarias y 10 de integración (`tests/server_packets.rs`). Las de integración codifican paquetes con el códec real del servidor (`encode_clientbound`) y comprueban campo a campo el formato de 26.2 y 26.1: movimiento, `LOGIN`, chunk completo con luz, bloques, objetos, entidades, teletransporte, el chat de jugador (`DisguisedChat`, con el tipo de chat remapeado) y el árbol de comandos (los tipos estables salen iguales; `uuid` baja a 56 y un tipo solo de 26.3 se ve como texto).
- El transporte se prueba con uno de memoria: paso directo, traducción, rechazo y compresión.

### Puerta Bedrock (`crates/mc-bedrock`)

- Listener UDP en `bedrock-port` (nuevo en `server.properties`, 19132 por defecto). Solo se abre con `enable-bedrock-compatibility=true`. No puede coincidir con `server-port`.
- RakNet:
  - ping sin conexión y pong con el MOTD, para la lista de servidores;
  - `OpenConnectionRequest1/2` (MTU, rechazo de otra versión de RakNet);
  - `ConnectionRequest` → `ConnectionRequestAccepted`;
  - ping conectado;
  - marcos fiables y ordenados, partidos en trozos y vueltos a juntar;
  - ACK de lo recibido.
- Capa de juego:
  - lotes `0xFE` con compresión zlib cruda desde los ajustes de red;
  - `RequestNetworkSettings` → `NetworkSettings`. Los protocolos anteriores al 649 reciben `PlayStatus` de cliente viejo;
  - `Login` offline: se lee el nombre de los JWT sin verificar firmas, también con el formato nuevo `Certificate`.
- Tras el `Login`, el cliente recibe un `Disconnect` que explica la situación: la conexión funciona, pero el mundo, las entidades y el inventario aún no se traducen, y puede entrar con Java 26.3, 26.2 o 26.1. Al arrancar con el interruptor encendido, el servidor escribe lo mismo en la consola.
- Desde entonces se añadió NetherNet en el mismo puerto (TCP `/v1/join` y WebRTC). Un cliente 26.62 entra por ahí. El anuncio es el protocolo 2225, no el 827. El trabajo de traducción está en [traduccion-bedrock.md](traduccion-bedrock.md).
- Pruebas (14): bytes de ping/pong, apertura, conjuntos de marcos, ACK/NACK, trozos, lote de `RequestNetworkSettings`, login con los dos formatos, el flujo entero hasta el rechazo y un ping por un socket real en 127.0.0.1.

### `server.properties`

- `enable-java-compatibility=true` ya se acepta, pero solo con `server-version=26.3`, el único perfil con traducciones completas.
- `enable-bedrock-compatibility=true` abre la puerta y explica qué falta.
- Nueva clave: `bedrock-port`.

## Qué no está hecho

- Java 1.21–1.21.11 (767–774): no hay traducción. Con la compatibilidad encendida se rechazan con mensaje claro. Para seguir bajando: un paso `26.1 → 1.21.11` con su tabla de paquetes (ViaVersion `ClientboundPackets1_21_9`/`1_21_11` y `Protocol1_21_11To26_1`) y sus tablas del generador. La estructura `JavaTarget` ya admite más versiones.
- Bedrock: `StartGame`, paquetes de recursos, definiciones de bioma y de objetos, el mundo en subchunks con estados de bloque de Bedrock (necesita el mapeo de GeyserMC y los hashes de estado), entidades, inventario, y la traducción del movimiento y del chat al modelo canónico. Tampoco se reenvían los marcos perdidos.
- Fase 8: no hay pruebas de sesión con un `Transport` de memoria. El transporte de memoria existe solo en las pruebas del traductor. No se movió código entre crates, para no chocar con las otras ramas.

## Sin verificar con un cliente real

Ni un cliente Java 26.2 o 26.1 ni un cliente Bedrock se han conectado. Todo está probado contra bytes del códec del servidor y contra el formato de las fuentes citadas. Puntos que hay que mirar primero con un cliente:

- que la respuesta a `SELECT_KNOWN_PACKS` con varias versiones de `core` funcione;
- el orden de los campos de `ENTITY_POSITION_SYNC` en 26.3;
- las reglas de sustitución de bloques nuevos;
- el MOTD de Bedrock (el protocolo anunciado quedó en 2225 / 1.26.62).
