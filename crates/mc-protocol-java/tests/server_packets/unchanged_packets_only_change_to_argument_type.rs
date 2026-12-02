
#[test]
fn unchanged_packets_only_change_their_id() {
    let mut translator = playing(JavaTarget::V26_2);
    for packet in [
        ClientboundPacket::SetHeldSlot { slot: 3 },
        ClientboundPacket::KeepAlive { id: 42 },
        ClientboundPacket::SystemChat {
            text: "hola".to_owned(),
        },
        ClientboundPacket::SetHealth {
            health: 20.0,
            food: 20,
            saturation: 5.0,
        },
        ClientboundPacket::SetTime { total_ticks: 1000 },
        ClientboundPacket::ForgetLevelChunk { x: 1, z: -1 },
    ] {
        let encoded = encode(&packet);
        let out = only(translator.clientbound(&encoded).unwrap());
        assert_eq!(&out[1..], &encoded[1..], "{packet:?}");
        assert_ne!(out[0], encoded[0], "{packet:?}: el id cambia en 26.2");
    }
}

/// Chat de jugador como lo escribe la sesión (`DisguisedChat`). El id coincide en
/// 26.1 y 26.3 (los paquetes nuevos van después); lo que cambia es el índice del
/// registro `minecraft:chat_type`.
#[test]
fn disguised_chat_keeps_the_text_and_remaps_the_chat_type() {
    for target in [JavaTarget::V26_2, JavaTarget::V26_1] {
        let chat_id = id_of(target.play_clientbound(), "DISGUISED_CHAT").unwrap();
        let (_, client_types) = target
            .tables()
            .registries
            .iter()
            .find(|(key, _)| *key == "minecraft:chat_type")
            .unwrap();
        let chat = client_types
            .iter()
            .position(|entry| *entry == "minecraft:chat")
            .unwrap() as i32;
        let say = client_types
            .iter()
            .position(|entry| *entry == "minecraft:say_command")
            .unwrap() as i32;

        // Sin el registro todavía el índice pasa tal cual: en vanilla el orden coincide.
        let mut translator = playing(target);
        let plain = chat_packet(0, None);
        let out = only(translator.clientbound(&plain).unwrap());
        assert_eq!(packet_id(&out), chat_id);
        assert_eq!(chat_holder(&out), 1);
        assert_eq!(chat_parts(&out), chat_parts(&plain));

        // Otro orden en el servidor, y un tipo que el cliente no tiene.
        let mut translator = with_chat_types(
            target,
            &[
                "minecraft:say_command",
                "minecraft:chat",
                "minecraft:custom",
            ],
        );
        let whispered = chat_packet(1, Some("Steve"));
        let out = only(translator.clientbound(&whispered).unwrap());
        assert_eq!(packet_id(&out), chat_id);
        assert_eq!(chat_holder(&out), chat + 1);
        assert_eq!(chat_parts(&out), chat_parts(&whispered));

        let said = chat_packet(0, None);
        let out = only(translator.clientbound(&said).unwrap());
        assert_eq!(chat_holder(&out), say + 1);
        assert_eq!(chat_parts(&out), chat_parts(&said));

        assert!(translator
            .clientbound(&chat_packet(2, None))
            .unwrap()
            .is_empty());
        assert_eq!(translator.dropped.get("DISGUISED_CHAT").copied(), Some(1));
    }
}

/// Configuración con el registro de tipos de chat del servidor, y luego juego.
fn with_chat_types(target: JavaTarget, server_entries: &[&str]) -> Translator {
    let mut translator = Translator::new(target);
    let mut handshake = vec![0x00];
    write_varint(&mut handshake, target.protocol());
    write_string(&mut handshake, "localhost");
    handshake.extend_from_slice(&25565u16.to_be_bytes());
    write_varint(&mut handshake, 2);
    translator.serverbound(&handshake).unwrap();
    translator.serverbound(&[0x03]).unwrap();
    let mut registry = Vec::new();
    write_varint(
        &mut registry,
        id_of(CONFIGURATION_CLIENTBOUND_26_3, "REGISTRY_DATA").unwrap(),
    );
    write_string(&mut registry, "minecraft:chat_type");
    write_varint(&mut registry, server_entries.len() as i32);
    for entry in server_entries {
        write_string(&mut registry, entry);
        registry.push(0);
    }
    assert_eq!(translator.clientbound(&registry).unwrap().len(), 1);
    translator.serverbound(&[0x03]).unwrap();
    assert_eq!(translator.phase(), Phase::Play);
    translator
}

fn chat_packet(chat_type: i32, target: Option<&str>) -> Vec<u8> {
    let mut sender = Text::literal("Alex");
    sender.style.insertion = Some("Alex".to_owned());
    encode(&ClientboundPacket::Server(ServerPacket::DisguisedChat {
        message: Text::literal("hola"),
        chat_type,
        sender,
        target: target.map(Text::literal),
    }))
}

fn packet_id(packet: &[u8]) -> i32 {
    Reader::new(packet).varint().unwrap()
}

fn chat_holder(packet: &[u8]) -> i32 {
    let mut reader = Reader::new(packet);
    reader.varint().unwrap();
    skip_network_nbt(&mut reader).unwrap();
    reader.varint().unwrap()
}

/// Mensaje, nombre y destinatario, sin el id de paquete ni el tipo de chat.
fn chat_parts(packet: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut reader = Reader::new(packet);
    reader.varint().unwrap();
    let message = nbt_bytes(&mut reader);
    reader.varint().unwrap();
    let sender = nbt_bytes(&mut reader);
    let target = reader.rest().to_vec();
    (message, sender, target)
}

fn nbt_bytes(reader: &mut Reader<'_>) -> Vec<u8> {
    let start = reader.position();
    skip_network_nbt(reader).unwrap();
    reader.since(start).to_vec()
}

struct Quiet;

impl CommandSource for Quiet {
    fn permission_level(&self) -> u8 {
        2
    }
}

fn noop(_: &mut Quiet, _: &CommandContext) -> CommandResult {
    Ok(1)
}

fn no_suggestions(_: &Quiet, _: &CommandContext) -> Vec<String> {
    Vec::new()
}

/// El árbol que escribe el dispatcher, con los tipos que usa la sesión.
#[test]
fn the_command_tree_reaches_26_2_and_26_1() {
    let mut dispatcher = CommandDispatcher::<Quiet>::new();
    dispatcher
        .register(literal("say").then(argument("message", ArgumentType::Message).executes(noop)));
    dispatcher.register(
        literal("effect").then(
            argument(
                "effect",
                ArgumentType::Resource {
                    registry: "minecraft:mob_effect",
                },
            )
            .executes(noop),
        ),
    );
    dispatcher.register(
        literal("give").then(argument("count", ArgumentType::integer_range(1, 64)).executes(noop)),
    );
    dispatcher
        .register(literal("tp").then(argument("targets", ArgumentType::players()).executes(noop)));
    dispatcher.register(
        literal("time").then(argument("time", ArgumentType::Time { min: 0 }).executes(noop)),
    );
    dispatcher.register(
        literal("gamemode").then(argument("gamemode", ArgumentType::GameMode).executes(noop)),
    );
    dispatcher
        .register(literal("team").then(argument("color", ArgumentType::TeamColor).executes(noop)));
    dispatcher.register(
        literal("pardon").then(
            argument("targets", ArgumentType::GameProfile)
                .suggests(no_suggestions)
                .executes(noop),
        ),
    );
    let encoded = encode(&ClientboundPacket::Server(ServerPacket::Commands {
        body: dispatcher.wire_body(2),
    }));
    for target in [JavaTarget::V26_2, JavaTarget::V26_1] {
        let mut translator = playing(target);
        let out = only(translator.clientbound(&encoded).unwrap());
        assert_eq!(
            out[0] as i32,
            id_of(target.play_clientbound(), "COMMANDS").unwrap()
        );
        assert_eq!(out, encoded, "{target:?}: estos tipos conservan el id");
    }
}

/// `uuid` baja de puesto y un tipo que solo existe en 26.3 se ve como texto.
#[test]
fn command_argument_ids_follow_the_client_registry() {
    let mut body = vec![4];
    body.extend_from_slice(&[0x00, 3, 1, 2, 3]);
    push_argument(&mut body, "who", 61);
    push_argument(&mut body, "anim", 60);
    push_argument(&mut body, "color", 16);
    body.push(0);
    let encoded = encode(&ClientboundPacket::Server(ServerPacket::Commands { body }));
    for target in [JavaTarget::V26_2, JavaTarget::V26_1] {
        let mut translator = playing(target);
        let out = only(translator.clientbound(&encoded).unwrap());
        let mut reader = Reader::new(&out);
        assert_eq!(
            reader.varint().unwrap(),
            id_of(target.play_clientbound(), "COMMANDS").unwrap()
        );
        assert_eq!(reader.varint().unwrap(), 4);
        assert_eq!(reader.u8().unwrap(), 0);
        assert_eq!(reader.varint().unwrap(), 3);
        reader.varint().unwrap();
        reader.varint().unwrap();
        reader.varint().unwrap();
        assert_eq!(argument_type(&mut reader, "who"), 56);
        assert_eq!(argument_type(&mut reader, "anim"), 5);
        assert_eq!(reader.varint().unwrap(), 1, "string entrecomillado");
        assert_eq!(argument_type(&mut reader, "color"), 16);
        assert_eq!(reader.varint().unwrap(), 0);
        assert!(reader.is_empty());
    }

    let mut unknown = vec![1, 0x02, 0, 1, b'x', 99, 0];
    let encoded = encode(&ClientboundPacket::Server(ServerPacket::Commands {
        body: unknown.split_off(0),
    }));
    let mut translator = playing(JavaTarget::V26_2);
    assert!(translator.clientbound(&encoded).unwrap().is_empty());
    assert_eq!(translator.dropped.get("COMMANDS").copied(), Some(1));
}

fn push_argument(body: &mut Vec<u8>, name: &str, argument_type: i32) {
    body.push(0x02);
    body.push(0);
    write_string(body, name);
    write_varint(body, argument_type);
}

fn argument_type(reader: &mut Reader<'_>, name: &str) -> i32 {
    assert_eq!(reader.u8().unwrap(), 0x02);
    assert_eq!(reader.varint().unwrap(), 0);
    assert_eq!(reader.string().unwrap(), name);
    reader.varint().unwrap()
}
