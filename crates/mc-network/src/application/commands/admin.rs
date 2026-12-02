//! Administración del servidor dedicado: `/kick`, `/ban`, `/ban-ip`, `/banlist`,
//! `/pardon`, `/pardon-ip`, `/op`, `/deop`, `/whitelist`, `/save-all`, `/save-off`,
//! `/save-on` y `/stop`.

use mc_commands::application::{argument, literal, CommandContext, CommandDispatcher};
use mc_commands::domain::access::{format_date, BanEntry, NameAndId};
use mc_commands::domain::arguments::ArgumentType;
use mc_commands::domain::error::{CommandError, CommandResult};
use mc_commands::domain::text::Text;

use super::{
    display_name, name_list, ok, order, players, profiles, success, Host, LEVEL_ADMINS,
    LEVEL_OWNERS,
};
use crate::application::hub::{unix_now, uuid_value, PlayerOrder};

pub(super) fn register<'h>(dispatcher: &mut CommandDispatcher<Host<'h>>) {
    dispatcher.register(
        literal("kick").requires(LEVEL_ADMINS).then(
            argument("targets", ArgumentType::players())
                .executes(kick)
                .then(argument("reason", ArgumentType::Message).executes(kick)),
        ),
    );
    dispatcher.register(
        literal("ban").requires(LEVEL_ADMINS).then(
            argument("targets", ArgumentType::GameProfile)
                .executes(ban)
                .then(argument("reason", ArgumentType::Message).executes(ban)),
        ),
    );
    dispatcher.register(
        literal("ban-ip").requires(LEVEL_ADMINS).then(
            argument("target", ArgumentType::word())
                .suggests(suggest_online)
                .executes(ban_ip)
                .then(argument("reason", ArgumentType::Message).executes(ban_ip)),
        ),
    );
    dispatcher.register(
        literal("banlist")
            .requires(LEVEL_ADMINS)
            .executes(banlist)
            .then(literal("ips").executes(banlist))
            .then(literal("players").executes(banlist)),
    );
    dispatcher.register(
        literal("pardon").requires(LEVEL_ADMINS).then(
            argument("targets", ArgumentType::GameProfile)
                .suggests(suggest_banned)
                .executes(pardon),
        ),
    );
    dispatcher.register(
        literal("pardon-ip").requires(LEVEL_ADMINS).then(
            argument("target", ArgumentType::word())
                .suggests(suggest_banned_ips)
                .executes(pardon_ip),
        ),
    );
    dispatcher.register(
        literal("op").requires(LEVEL_ADMINS).then(
            argument("targets", ArgumentType::GameProfile)
                .suggests(suggest_non_ops)
                .executes(op),
        ),
    );
    dispatcher.register(
        literal("deop").requires(LEVEL_ADMINS).then(
            argument("targets", ArgumentType::GameProfile)
                .suggests(suggest_ops)
                .executes(deop),
        ),
    );
    dispatcher.register(
        literal("whitelist")
            .requires(LEVEL_ADMINS)
            .then(literal("on").executes(whitelist_on))
            .then(literal("off").executes(whitelist_off))
            .then(literal("list").executes(whitelist_list))
            .then(
                literal("add")
                    .then(argument("targets", ArgumentType::GameProfile).executes(whitelist_add)),
            )
            .then(
                literal("remove").then(
                    argument("targets", ArgumentType::GameProfile)
                        .suggests(suggest_whitelisted)
                        .executes(whitelist_remove),
                ),
            )
            .then(literal("reload").executes(whitelist_reload)),
    );
    dispatcher.register(
        literal("save-all")
            .requires(LEVEL_OWNERS)
            .executes(save_all)
            .then(literal("flush").executes(save_all)),
    );
    dispatcher.register(
        literal("save-off")
            .requires(LEVEL_OWNERS)
            .executes(save_off),
    );
    dispatcher.register(literal("save-on").requires(LEVEL_OWNERS).executes(save_on));
    dispatcher.register(literal("stop").requires(LEVEL_OWNERS).executes(stop));
}

fn suggest_online(host: &Host<'_>, _: &CommandContext) -> Vec<String> {
    super::online_names(host)
}

fn suggest_banned(host: &Host<'_>, _: &CommandContext) -> Vec<String> {
    host.hub()
        .access()
        .banned_players
        .iter()
        .map(|entry| entry.target.name.clone())
        .collect()
}

fn suggest_banned_ips(host: &Host<'_>, _: &CommandContext) -> Vec<String> {
    host.hub()
        .access()
        .banned_ips
        .iter()
        .map(|entry| entry.target.clone())
        .collect()
}

fn suggest_ops(host: &Host<'_>, _: &CommandContext) -> Vec<String> {
    host.hub()
        .access()
        .ops
        .iter()
        .map(|entry| entry.user.name.clone())
        .collect()
}

fn suggest_non_ops(host: &Host<'_>, _: &CommandContext) -> Vec<String> {
    let hub = host.hub();
    host.online()
        .into_iter()
        .filter(|player| !hub.is_op(player.uuid))
        .map(|player| player.name)
        .collect()
}

fn suggest_whitelisted(host: &Host<'_>, _: &CommandContext) -> Vec<String> {
    host.hub()
        .access()
        .whitelist
        .iter()
        .map(|entry| entry.name.clone())
        .collect()
}

fn reason_or_default(context: &CommandContext, default_key: &str) -> (Option<String>, Text) {
    match context.string("reason") {
        Ok(reason) if !reason.is_empty() => (Some(reason.clone()), Text::literal(reason)),
        _ => (None, Text::key(default_key)),
    }
}

fn kick(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = players(host, context, "targets")?;
    let (_, reason) = reason_or_default(context, "multiplayer.disconnect.kicked");
    for target in &targets {
        order(host, target.entity_id, PlayerOrder::Kick(reason.clone()));
        let name = display_name(host, &target.name);
        success(
            host,
            Text::translatable("commands.kick.success", vec![name, reason.clone()]),
            true,
        );
    }
    ok(targets.len())
}

fn ban(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let targets = profiles(host, context, "targets")?;
    let (reason, reason_text) =
        reason_or_default(context, "multiplayer.disconnect.banned.reason.default");
    let source = host.source().name.clone();
    let mut count = 0;
    for (name, uuid) in targets {
        let entry = BanEntry {
            target: NameAndId {
                uuid: uuid_value(uuid),
                name: name.clone(),
            },
            created: format_date(unix_now()),
            source: source.clone(),
            expires: None,
            reason: reason.clone(),
        };
        if !host.hub().access().ban_player(entry) {
            continue;
        }
        count += 1;
        success(
            host,
            Text::translatable(
                "commands.ban.success",
                vec![Text::literal(name.clone()), reason_text.clone()],
            ),
            true,
        );
        if let Some(online) = host.hub().player_by_name(&name) {
            order(
                host,
                online.entity_id,
                PlayerOrder::Kick(Text::key("multiplayer.disconnect.banned")),
            );
        }
    }
    if count == 0 {
        return Err(CommandError::translated("commands.ban.failed", vec![]));
    }
    host.hub().save_access();
    Ok(count)
}

fn ban_ip(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let target = context.string("target")?;
    let ip = if target.parse::<std::net::IpAddr>().is_ok() {
        target
    } else {
        match host
            .hub()
            .player_by_name(&target)
            .and_then(|player| player.address)
        {
            Some(address) => address,
            None => return Err(CommandError::translated("commands.banip.invalid", vec![])),
        }
    };
    let (reason, reason_text) =
        reason_or_default(context, "multiplayer.disconnect.banned.reason.default");
    let entry = BanEntry {
        target: ip.clone(),
        created: format_date(unix_now()),
        source: host.source().name.clone(),
        expires: None,
        reason,
    };
    if !host.hub().access().ban_ip(entry) {
        return Err(CommandError::translated("commands.banip.failed", vec![]));
    }
    host.hub().save_access();
    success(
        host,
        Text::translatable(
            "commands.banip.success",
            vec![Text::literal(ip.clone()), reason_text],
        ),
        true,
    );
    let affected: Vec<_> = host
        .hub()
        .players()
        .into_iter()
        .filter(|player| player.address.as_deref() == Some(ip.as_str()))
        .collect();
    if !affected.is_empty() {
        let names: Vec<String> = affected.iter().map(|player| player.name.clone()).collect();
        success(
            host,
            Text::translatable(
                "commands.banip.info",
                vec![Text::literal(affected.len().to_string()), name_list(&names)],
            ),
            true,
        );
    }
    for player in &affected {
        order(
            host,
            player.entity_id,
            PlayerOrder::Kick(Text::key("multiplayer.disconnect.ip_banned")),
        );
    }
    ok(affected.len())
}

fn banlist(host: &mut Host<'_>, context: &CommandContext) -> CommandResult {
    let words: Vec<&str> = context
        .path
        .iter()
        .map(|(_, start, end)| &context.input[*start..*end])
        .collect();
    let (show_players, show_ips) = match words.last() {
        Some(&"ips") => (false, true),
        Some(&"players") => (true, false),
        _ => (true, true),
    };
    let mut entries: Vec<(String, String, Option<String>)> = Vec::new();
    {
        let access = host.hub().access();
        if show_players {
            entries.extend(access.banned_players.iter().map(|entry| {
                (
                    entry.target.name.clone(),
                    entry.source.clone(),
                    entry.reason.clone(),
                )
            }));
        }
        if show_ips {
            entries.extend(access.banned_ips.iter().map(|entry| {
                (
                    entry.target.clone(),
                    entry.source.clone(),
                    entry.reason.clone(),
                )
            }));
        }
    }
    if entries.is_empty() {
        success(host, Text::key("commands.banlist.none"), false);
        return Ok(0);
    }
    success(
        host,
        Text::translatable(
            "commands.banlist.list",
            vec![Text::literal(entries.len().to_string())],
        ),
        false,
    );
    for (name, source, reason) in &entries {
        let reason = match reason {
            Some(reason) => Text::literal(reason.clone()),
            None => Text::key("multiplayer.disconnect.banned.reason.default"),
        };
        success(
            host,
            Text::translatable(
                "commands.banlist.entry",
                vec![
                    Text::literal(name.clone()),
                    Text::literal(source.clone()),
                    reason,
                ],
            ),
            false,
        );
    }
    ok(entries.len())
}
include!("admin/pardon_to_stop.rs");
