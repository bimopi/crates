//! Pruebas de los comandos de vanilla con el anfitrión de prueba.

use std::sync::Arc;

use mc_commands::domain::text::Text;

use super::testing::{snapshot, world_time, FakeHost};
use crate::application::hub::PlayerOrder;
use crate::domain::block_registry::BlockRegistry;
use crate::domain::server_packets::{BossEventOperation, ServerPacket, TeamAction};
use crate::domain::{BlockCoord, ClientboundPacket};

const BLOCKS: &str = r#"{
    "minecraft:air": {"states": [{"id": 0, "default": true}]},
    "minecraft:stone": {"states": [{"id": 1, "default": true}]},
    "minecraft:oak_slab": {
        "properties": {"type": ["top", "bottom"]},
        "states": [
            {"id": 10, "properties": {"type": "top"}},
            {"id": 11, "default": true, "properties": {"type": "bottom"}}
        ]
    }
}"#;

fn with_blocks(mut host: FakeHost) -> FakeHost {
    let registry = Arc::new(BlockRegistry::parse(BLOCKS).unwrap());
    host.hub = std::mem::replace(
        &mut host.hub,
        crate::application::hub::ServerHub::new(Default::default()),
    )
    .with_blocks(registry);
    host
}

#[test]
fn a_player_without_permission_cannot_change_their_game_mode() {
    let mut host = FakeHost::player(0);
    assert_eq!(host.run("gamemode creative"), None);
    assert_eq!(
        host.feedback[0].plain(),
        "Unknown or incomplete command. See below for error"
    );
    assert!(host.self_orders.is_empty());
}

#[test]
fn gamemode_applies_to_self_and_to_others() {
    let mut host = FakeHost::player(2);
    let alex = host.add_player(snapshot(2, "Alex", 5.0, 5.0));
    assert_eq!(host.run("gamemode creative"), Some(1));
    assert!(matches!(host.self_orders[0], PlayerOrder::SetGameMode(1)));
    assert_eq!(host.last_feedback(), "Set own game mode to Creative Mode");
    assert_eq!(host.run("gamemode spectator Alex"), Some(1));
    let orders: Vec<PlayerOrder> = alex.try_iter().collect();
    assert!(orders
        .iter()
        .any(|order| matches!(order, PlayerOrder::SetGameMode(3))));
    assert_eq!(
        host.last_feedback(),
        "Set Alex's game mode to Spectator Mode"
    );
}

#[test]
fn give_and_clear_reach_the_target_sessions() {
    let mut host = FakeHost::player(2);
    let alex = host.add_player(snapshot(2, "Alex", 5.0, 5.0));
    assert_eq!(host.run("give Alex minecraft:diamond 70"), Some(1));
    let diamond = mc_registry::domain::item_registry::item_id("diamond").unwrap();
    assert!(matches!(
        alex.try_recv(),
        Ok(PlayerOrder::Give { item_id, count: 70 }) if item_id == diamond
    ));
    assert!(host.run("give Alex diamond 6401").is_none());
    assert_eq!(host.run("clear"), Some(3));
    assert_eq!(host.last_feedback(), "Removed 3 item(s) from player Steve");
}

#[test]
fn teleport_resolves_coordinates_and_other_players() {
    let mut host = FakeHost::player(2);
    let alex = host.add_player(snapshot(2, "Alex", 100.0, -20.0));
    assert_eq!(host.run("tp ~1 70 ~-1"), Some(1));
    assert!(matches!(
        host.self_orders[0],
        PlayerOrder::Teleport { x, y, z, .. } if x == 1.5 && y == 70.0 && z == -0.5
    ));
    assert_eq!(host.run("tp Alex"), Some(1));
    assert!(matches!(host.self_orders[1], PlayerOrder::Teleport { x, .. } if x == 100.0));
    assert_eq!(host.run("teleport Alex 0 64 0 90 0"), Some(1));
    assert!(matches!(alex.try_recv(), Ok(PlayerOrder::Teleport { yaw, .. }) if yaw == 90.0));
    assert!(host.run("tp @a 0 99999999 0").is_none());
}

#[test]
fn time_weather_difficulty_and_gamerules_change_the_world() {
    let mut host = FakeHost::console();
    assert_eq!(host.run("time set noon"), Some(6000));
    assert_eq!(world_time(&host), 6000);
    host.run("time add 1d");
    assert_eq!(host.run("time query daytime"), Some(6000));
    assert_eq!(host.run("time query day"), Some(1));
    assert_eq!(host.run("weather thunder 10s"), Some(200));
    assert_eq!(host.world.lock().unwrap().weather(), 2);
    assert_eq!(host.world.lock().unwrap().weather_remaining(), 200);
    assert_eq!(host.run("difficulty hard"), Some(0));
    assert!(host
        .broadcasts
        .contains(&ClientboundPacket::ChangeDifficulty {
            level: 3,
            locked: false
        }));
    assert!(host.run("difficulty hard").is_none());
    assert_eq!(host.run("gamerule keep_inventory true"), Some(1));
    assert!(host
        .world
        .lock()
        .unwrap()
        .game_rules()
        .bool("keep_inventory"));
    assert!(host.run("gamerule minecraft:keep_inventory true").is_none());
    assert_eq!(
        host.last_feedback(),
        "Game rule keep_inventory is already set to true"
    );
    assert_eq!(host.run("gamerule random_tick_speed"), Some(3));
    assert!(host
        .run("gamerule max_snow_accumulation_height 9")
        .is_none());
}

#[test]
fn ops_bans_and_the_whitelist_follow_vanilla() {
    let mut host = FakeHost::console();
    let alex = host.add_player(snapshot(2, "Alex", 0.0, 0.0));
    assert_eq!(host.run("op Alex"), Some(1));
    assert_eq!(
        host.hub.permission_level(crate::domain::Uuid::from_u128(2)),
        4
    );
    assert!(matches!(
        alex.try_recv(),
        Ok(PlayerOrder::RefreshPermissions)
    ));
    assert!(host.run("op Alex").is_none());
    assert_eq!(host.run("deop Alex"), Some(1));
    assert_eq!(host.run("ban Griefer por romper"), Some(1));
    assert!(host.run("ban Griefer").is_none());
    assert_eq!(host.run("banlist"), Some(1));
    assert_eq!(host.run("pardon Griefer"), Some(1));
    assert_eq!(host.run("ban-ip 10.0.0.1"), Some(0));
    assert_eq!(host.run("pardon-ip 10.0.0.1"), Some(1));
    assert!(host.run("pardon-ip nada").is_none());
    assert_eq!(host.run("whitelist on"), Some(1));
    assert!(host.hub.whitelist_enabled());
    assert_eq!(host.run("whitelist add Alex"), Some(1));
    assert_eq!(host.run("whitelist list"), Some(1));
    assert_eq!(host.run("kick Alex adiós"), Some(1));
    let orders: Vec<PlayerOrder> = alex.try_iter().collect();
    assert!(orders
        .iter()
        .any(|order| matches!(order, PlayerOrder::Kick(text) if text.plain() == "adiós")));
}

#[test]
fn chat_commands_send_to_the_right_players() {
    let mut host = FakeHost::player(2);
    host.add_player(snapshot(2, "Alex", 0.0, 0.0));
    assert_eq!(host.run("msg Alex hola"), Some(1));
    assert!(host.sent.iter().any(|(id, packet)| *id == 2
        && matches!(packet, ClientboundPacket::Server(ServerPacket::DisguisedChat { message, .. }) if message.plain() == "hola")));
    assert_eq!(host.run("tell Alex otra vez"), Some(1));
    assert_eq!(host.run("say hola a @a"), Some(1));
    assert!(host.broadcasts.iter().any(|packet| matches!(packet,
        ClientboundPacket::Server(ServerPacket::DisguisedChat { message, .. }) if message.plain() == "hola a Steve, Alex")));
    assert_eq!(
        host.run(r#"tellraw @a {"text":"aviso","color":"red"}"#),
        Some(2)
    );
    assert_eq!(host.run("title Alex title \"Hola\""), Some(1));
    assert!(host.sent.iter().any(|(id, packet)| *id == 2
        && *packet
            == ClientboundPacket::Server(ServerPacket::SetTitleText(Text::literal("Hola")))));
    assert_eq!(host.run("title @a times 10 70 20"), Some(2));
    assert_eq!(host.run("list"), Some(2));
    assert_eq!(
        host.last_feedback(),
        "There are 2 of a max of 20 players online: Steve, Alex"
    );
    assert!(host.run("help").unwrap() > 10);
}

#[test]
fn setblock_and_fill_group_changes_by_section() {
    let mut host = with_blocks(FakeHost::console());
    assert_eq!(host.run("setblock 0 70 0 oak_slab[type=top]"), Some(1));
    assert_eq!(
        host.world
            .lock()
            .unwrap()
            .block_state(BlockCoord::new(0, 70, 0)),
        10
    );
    assert!(host.run("setblock 0 70 0 oak_slab[type=top]").is_none());
    assert!(host.run("setblock 0 70 0 oak_slab[color=red]").is_none());
    host.broadcasts.clear();
    assert_eq!(host.run("fill 0 80 0 3 81 3 stone"), Some(32));
    let sections = host
        .broadcasts
        .iter()
        .filter(|packet| {
            matches!(
                packet,
                ClientboundPacket::Server(ServerPacket::SectionBlocksUpdate { .. })
            )
        })
        .count();
    assert_eq!(sections, 1);
    assert_eq!(host.run("fill 0 80 0 3 81 3 air replace stone"), Some(32));
    assert!(host.run("fill 0 0 0 100 100 100 stone").is_none());
    assert_eq!(host.run("fill 0 90 0 2 92 2 stone hollow"), Some(26));
    assert_eq!(host.run("clone 0 90 0 2 92 2 10 90 10"), Some(27));
    assert!(host.run("clone 0 90 0 2 92 2 1 90 1").is_none());
    assert!(host.run("setblock 1000 70 0 stone").is_none());
}

#[test]
fn scoreboards_teams_and_bossbars_announce_their_changes() {
    let mut host = FakeHost::player(2);
    assert_eq!(host.run("scoreboard objectives add kills dummy"), Some(1));
    assert_eq!(host.run("scoreboard players set Steve kills 5"), Some(5));
    assert_eq!(host.run("scoreboard players add @s kills 2"), Some(7));
    assert_eq!(host.run("scoreboard players get Steve kills"), Some(7));
    assert_eq!(
        host.run("scoreboard objectives setdisplay sidebar kills"),
        Some(0)
    );
    assert!(host.broadcasts.iter().any(|packet| *packet
        == ClientboundPacket::Server(ServerPacket::SetScore {
            holder: "Steve".into(),
            objective: "kills".into(),
            value: 7
        })));
    assert_eq!(host.run("team add rojo"), Some(1));
    assert_eq!(host.run("team join rojo"), Some(1));
    assert_eq!(host.run("team modify rojo color red"), Some(0));
    assert!(host.broadcasts.iter().any(|packet| matches!(packet,
        ClientboundPacket::Server(ServerPacket::SetPlayerTeam { action: TeamAction::Join(members), .. }) if members == &vec!["Steve".to_owned()])));
    assert_eq!(host.run("bossbar add jefe \"El jefe\""), Some(1));
    assert_eq!(host.run("bossbar set minecraft:jefe players @s"), Some(1));
    assert!(host.sent.iter().any(|(id, packet)| *id == 1
        && matches!(
            packet,
            ClientboundPacket::Server(ServerPacket::BossEvent {
                operation: BossEventOperation::Add { .. },
                ..
            })
        )));
    assert_eq!(host.run("bossbar set minecraft:jefe value 50"), Some(50));
    assert_eq!(host.run("bossbar get minecraft:jefe value"), Some(50));
}

#[test]
fn hooks_fail_clearly_and_summon_spawns_known_mobs() {
    let mut host = FakeHost::player(2);
    assert!(host.run("effect give @s minecraft:speed 10 1").is_none());
    assert!(host.last_feedback().contains("todavía no está disponible"));
    assert!(host.run("xp add @s 5 levels").is_none());
    assert_eq!(host.run("summon cow ~ ~ ~"), Some(1));
    assert_eq!(host.world.lock().unwrap().mobs().len(), 1);
    assert_eq!(host.run("kill @e[type=cow]"), Some(1));
    assert!(host.world.lock().unwrap().mobs().is_empty());
}

#[test]
fn save_and_stop_reach_the_hub() {
    let mut host = FakeHost::console();
    assert_eq!(host.run("save-off"), Some(1));
    assert!(host.hub.saving_disabled());
    assert!(host.run("save-off").is_none());
    assert_eq!(host.run("save-on"), Some(1));
    assert_eq!(host.run("save-all flush"), Some(1));
    assert_eq!(
        host.hub.take_save_request(),
        crate::application::hub::SAVE_FLUSH
    );
    assert_eq!(host.run("stop"), Some(1));
    assert!(host.hub.stop_requested());
}

#[test]
fn the_tree_is_filtered_by_permission_and_suggests_names() {
    let dispatcher = super::dispatcher();
    let everyone = dispatcher.wire_body(0);
    let owner = dispatcher.wire_body(4);
    assert!(owner.len() > everyone.len() * 4);
    let mut host = FakeHost::player(3);
    host.add_player(snapshot(2, "Alex", 0.0, 0.0));
    host.run("ban Griefer");
    let suggestions = dispatcher.suggest(&host, "pardon G");
    assert_eq!(suggestions.matches, vec!["Griefer".to_owned()]);
    let suggestions = dispatcher.suggest(&host, "gamemode creative A");
    assert_eq!(suggestions.matches, vec!["Alex".to_owned()]);
}
