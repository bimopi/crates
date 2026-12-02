//! Chat y mensajes: `/help`, `/list`, `/say`, `/me`, `/msg` (`/tell`, `/w`), `/teammsg`
//! (`/tm`), `/tellraw` y `/title`.

use mc_commands::application::{argument, literal, CommandContext, CommandDispatcher};
use mc_commands::domain::arguments::ArgumentType;
use mc_commands::domain::error::{CommandError, CommandResult};
use mc_commands::domain::reader::StringReader;
use mc_commands::domain::selector::EntitySelector;
use mc_commands::domain::text::Text;

use super::{
    display_name, ok, players, select, single_or_multiple, success, Host, LEVEL_GAMEMASTERS,
};
use crate::domain::server_packets::ServerPacket;
use crate::domain::ClientboundPacket;

pub(super) fn register<'h>(dispatcher: &mut CommandDispatcher<Host<'h>>) {
    dispatcher.register(
        literal("help")
            .executes(help_all)
            .then(argument("command", ArgumentType::greedy()).executes(help_command)),
    );
    dispatcher.register(
        literal("list")
            .executes(list)
            .then(literal("uuids").executes(list_uuids)),
    );
    dispatcher.register(
        literal("say")
            .requires(LEVEL_GAMEMASTERS)
            .then(argument("message", ArgumentType::Message).executes(say)),
    );
    dispatcher.register(literal("me").then(argument("action", ArgumentType::Message).executes(me)));
    dispatcher.register(
        literal("msg").then(
            argument("targets", ArgumentType::players())
                .then(argument("message", ArgumentType::Message).executes(msg)),
        ),
    );
    dispatcher.register(literal("tell").redirect(&["msg"]));
    dispatcher.register(literal("w").redirect(&["msg"]));
    dispatcher.register(
        literal("teammsg").then(argument("message", ArgumentType::Message).executes(teammsg)),
    );
    dispatcher.register(literal("tm").redirect(&["teammsg"]));
    dispatcher.register(
        literal("tellraw").requires(LEVEL_GAMEMASTERS).then(
            argument("targets", ArgumentType::players())
                .then(argument("message", ArgumentType::Component).executes(tellraw)),
        ),
    );
    dispatcher.register(
        literal("title").requires(LEVEL_GAMEMASTERS).then(
            argument("targets", ArgumentType::players())
                .then(literal("clear").executes(title_clear))
                .then(literal("reset").executes(title_reset))
                .then(
                    literal("title")
                        .then(argument("title", ArgumentType::Component).executes(title_title)),
                )
                .then(
                    literal("subtitle")
                        .then(argument("title", ArgumentType::Component).executes(title_subtitle)),
                )
                .then(
                    literal("actionbar")
                        .then(argument("title", ArgumentType::Component).executes(title_actionbar)),
                )
                .then(
                    literal("times").then(
                        argument("fadeIn", ArgumentType::Time { min: 0 }).then(
                            argument("stay", ArgumentType::Time { min: 0 }).then(
                                argument("fadeOut", ArgumentType::Time { min: 0 })
                                    .executes(title_times),
                            ),
                        ),
                    ),
                ),
        ),
    );
}

fn help_all(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    let level = host.permission_level();
    let usages = super::dispatcher().smart_usage(level);
    for usage in &usages {
        host.feedback(Text::literal(format!("/{usage}")));
    }
    ok(usages.len())
}

fn help_command(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let command = context.string("command")?;
    let name = command.split_whitespace().next().unwrap_or("");
    let level = host.permission_level();
    let Some(usages) = super::dispatcher().usage_for(name, level) else {
        return Err(CommandError::translated("commands.help.failed", vec![]));
    };
    for usage in &usages {
        host.feedback(Text::literal(format!("/{usage}")));
    }
    ok(usages.len())
}

fn list_with(host: &mut Host<'_>, with_uuids: bool) -> CommandResult {
    let online = host.online();
    let names: Vec<Text> = online
        .iter()
        .map(|player| {
            if with_uuids {
                Text::translatable(
                    "commands.list.nameAndId",
                    vec![
                        Text::literal(player.name.clone()),
                        Text::literal(mc_commands::domain::selector::format_uuid(
                            super::uuid_value(player.uuid),
                        )),
                    ],
                )
            } else {
                Text::literal(player.name.clone())
            }
        })
        .collect();
    let mut joined = Text::empty();
    for (index, name) in names.into_iter().enumerate() {
        if index > 0 {
            joined = joined.append(Text::literal(", "));
        }
        joined = joined.append(name);
    }
    let max = host.hub().config.max_players;
    success(
        host,
        Text::translatable(
            "commands.list.players",
            vec![
                Text::literal(online.len().to_string()),
                Text::literal(max.to_string()),
                joined,
            ],
        ),
        false,
    );
    ok(online.len())
}

fn list(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    list_with(host, false)
}

fn list_uuids(host: &mut Host<'_>, _: &CommandContext) -> CommandResult {
    list_with(host, true)
}

/// `MessageArgument`: los selectores dentro del mensaje se cambian por los nombres, si
/// quien escribe tiene permiso para usarlos (nivel 2, como vanilla).
pub(super) fn resolve_message(host: &Host<'_>, raw: &str) -> Text {
    if host.permission_level() < LEVEL_GAMEMASTERS || !raw.contains('@') {
        return Text::literal(raw);
    }
    let mut out = Text::empty();
    let mut plain = String::new();
    let mut reader = StringReader::new(raw);
    while reader.can_read() {
        let start = reader.cursor();
        if reader.peek() == '@' && "parsen".contains(reader.peek_at(1)) && reader.peek_at(1) != '\0'
        {
            if let Ok(selector) = EntitySelector::parse(&mut reader) {
                let names: Vec<String> = select(host, &selector)
                    .into_iter()
                    .map(|target| target.name)
                    .collect();
                if !plain.is_empty() {
                    out = out.append(Text::literal(std::mem::take(&mut plain)));
                }
                out = out.append(super::name_list(&names));
                continue;
            }
            reader.set_cursor(start);
        }
        plain.push(reader.read());
    }
    if !plain.is_empty() {
        out = out.append(Text::literal(plain));
    }
    out
}

fn chat_packet(
    host: &Host<'_>,
    chat_type: &str,
    message: Text,
    sender: Text,
    target: Option<Text>,
) -> ClientboundPacket {
    ClientboundPacket::Server(ServerPacket::DisguisedChat {
        message,
        chat_type: host.chat_type(chat_type),
        sender,
        target,
    })
}

fn say(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let raw = context.string("message")?;
    let message = resolve_message(host, &raw);
    let sender = host.source().display.clone();
    println!("[{}] {}", host.source().name, message.plain());
    let packet = chat_packet(host, "minecraft:say_command", message, sender, None);
    host.broadcast(&packet);
    Ok(1)
}

fn me(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let raw = context.string("action")?;
    let message = resolve_message(host, &raw);
    let sender = host.source().display.clone();
    println!("* {} {}", host.source().name, message.plain());
    let packet = chat_packet(host, "minecraft:emote_command", message, sender, None);
    host.broadcast(&packet);
    Ok(1)
}

fn msg(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = players(host, context, "targets")?;
    let raw = context.string("message")?;
    let message = resolve_message(host, &raw);
    let sender = host.source().display.clone();
    for target in &targets {
        let target_name = display_name(host, &target.name);
        let incoming = chat_packet(
            host,
            "minecraft:msg_command_incoming",
            message.clone(),
            sender.clone(),
            None,
        );
        host.send_to(target.entity_id, &incoming);
        // El eco para quien escribe: "Le susurras a X: ...".
        let outgoing = chat_packet(
            host,
            "minecraft:msg_command_outgoing",
            message.clone(),
            sender.clone(),
            Some(target_name),
        );
        if host.source().entity_id.is_some() {
            let me = host.source().entity_id.unwrap_or_default();
            host.send_to(me, &outgoing);
        } else {
            host.feedback(Text::translatable(
                "commands.message.display.outgoing",
                vec![Text::literal(target.name.clone()), message.clone()],
            ));
        }
    }
    ok(targets.len())
}

fn teammsg(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let source = super::source_player(host)?;
    let raw = context.string("message")?;
    let message = resolve_message(host, &raw);
    let (team_name, members) = {
        let board = host.hub().scoreboard();
        let Some(team) = board.team_of(&source.name) else {
            return Err(CommandError::translated(
                "commands.teammsg.failed.noteam",
                vec![],
            ));
        };
        (team.formatted_name(), team.members.clone())
    };
    let sender = host.source().display.clone();
    let online = host.online();
    let mut count = 0;
    for player in online
        .iter()
        .filter(|player| members.contains(&player.name))
    {
        let kind = if player.entity_id == source.entity_id {
            "minecraft:team_msg_command_outgoing"
        } else {
            "minecraft:team_msg_command_incoming"
        };
        let packet = chat_packet(
            host,
            kind,
            message.clone(),
            sender.clone(),
            Some(team_name.clone()),
        );
        host.send_to(player.entity_id, &packet);
        count += 1;
    }
    ok(count)
}

fn tellraw(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = players(host, context, "targets")?;
    let message = context.text("message")?;
    for target in &targets {
        host.send_to(
            target.entity_id,
            &ClientboundPacket::Server(ServerPacket::SystemMessage {
                message: message.clone(),
                overlay: false,
            }),
        );
    }
    ok(targets.len())
}

fn send_title(
    host: &mut Host<'_>,
    context: &CommandContext,
    packet: ServerPacket,
    key: &str,
) -> CommandResult {
    let targets = players(host, context, "targets")?;
    for target in &targets {
        host.send_to(target.entity_id, &ClientboundPacket::Server(packet.clone()));
    }
    let message = single_or_multiple(key, &targets, Vec::new());
    success(host, message, true);
    ok(targets.len())
}

fn title_clear(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    send_title(
        host,
        context,
        ServerPacket::ClearTitles { reset: false },
        "commands.title.cleared",
    )
}

fn title_reset(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    send_title(
        host,
        context,
        ServerPacket::ClearTitles { reset: true },
        "commands.title.reset",
    )
}

fn title_title(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let title = context.text("title")?;
    send_title(
        host,
        context,
        ServerPacket::SetTitleText(title),
        "commands.title.show.title",
    )
}

fn title_subtitle(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let title = context.text("title")?;
    send_title(
        host,
        context,
        ServerPacket::SetSubtitleText(title),
        "commands.title.show.subtitle",
    )
}

fn title_actionbar(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let title = context.text("title")?;
    send_title(
        host,
        context,
        ServerPacket::SetActionBarText(title),
        "commands.title.show.actionbar",
    )
}

fn title_times(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let packet = ServerPacket::SetTitlesAnimation {
        fade_in: context.int("fadeIn")?,
        stay: context.int("stay")?,
        fade_out: context.int("fadeOut")?,
    };
    send_title(host, context, packet, "commands.title.times")
}
