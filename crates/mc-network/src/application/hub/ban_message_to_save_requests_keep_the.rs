
fn ban_message(key: &str, reason: Option<&str>, expires: Option<&str>) -> Text {
    let reason = match reason {
        Some(reason) => Text::literal(reason),
        None => Text::key("multiplayer.disconnect.banned.reason.default"),
    };
    let mut message = Text::translatable(key, vec![reason]);
    if let Some(expires) = expires {
        message = message.append(Text::translatable(
            "multiplayer.disconnect.banned.expiration",
            vec![Text::literal(expires)],
        ));
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_commands::domain::access::{format_date, BanEntry};

    fn info(entity_id: i32, name: &str) -> PlayerInfo {
        PlayerInfo {
            entity_id,
            uuid: Uuid::from_u128(entity_id as u128),
            name: name.to_owned(),
            game_mode: 0,
            latency: 0,
            address: None,
            subscription: entity_id as u64,
            xp_level: 0,
            xp_points: 0,
        }
    }

    #[test]
    fn orders_reach_the_player_inbox() {
        let hub = ServerHub::new(ServerConfig::default());
        let inbox = hub.join(info(1, "Steve"));
        assert!(hub.order(1, PlayerOrder::Kill));
        assert!(matches!(inbox.try_recv(), Ok(PlayerOrder::Kill)));
        assert_eq!(hub.player_by_name("steve").map(|p| p.entity_id), Some(1));
        hub.leave(1);
        assert!(!hub.order(1, PlayerOrder::Kill));
    }

    #[test]
    fn login_checks_follow_vanilla_order() {
        let hub = ServerHub::new(ServerConfig {
            max_players: 1,
            ..ServerConfig::default()
        });
        let steve = Uuid::from_u128(5);
        assert!(hub.check_login(steve, "Steve", None, 0).is_ok());
        assert_eq!(
            hub.check_login(steve, "Steve", None, 1),
            Err(Box::new(Text::key("multiplayer.disconnect.server_full")))
        );
        hub.set_whitelist_enabled(true);
        assert_eq!(
            hub.check_login(steve, "Steve", None, 0),
            Err(Box::new(Text::key(
                "multiplayer.disconnect.not_whitelisted"
            )))
        );
        hub.access().ban_player(BanEntry {
            target: NameAndId {
                uuid: 5,
                name: "Steve".to_owned(),
            },
            created: format_date(0),
            source: "Server".to_owned(),
            expires: None,
            reason: Some("griefing".to_owned()),
        });
        let error = hub.check_login(steve, "Steve", None, 0).unwrap_err();
        assert_eq!(
            error.plain(),
            "You are banned from this server.\nReason: griefing"
        );
    }

    #[test]
    fn save_requests_keep_the_strongest() {
        let hub = ServerHub::new(ServerConfig::default());
        hub.request_save(false);
        hub.request_save(true);
        hub.request_save(false);
        assert_eq!(hub.take_save_request(), SAVE_FLUSH);
        assert_eq!(hub.take_save_request(), SAVE_NONE);
    }
}
