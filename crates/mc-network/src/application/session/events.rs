// Llamadas al bus de plugins. Si no hay oyentes de ese tipo, no se construye nada.

use crate::ports::game_events::{BlockChange, ChatLine, DamageHit, EventKind, PlayerActor, PluginMessage};

impl<'a, T, P, E, R, B, D, S> Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{
    fn actor(&self) -> PlayerActor {
        PlayerActor {
            entity_id: self.entity_id,
            name: self.player_name.clone(),
            uuid: self.uuid.to_be_bytes(),
        }
    }

    fn join_event(&self) {
        if self.events.listeners(EventKind::Join) == 0 {
            return;
        }
        self.events.player_join(&self.actor());
    }

    fn quit_event(&self) {
        if self.events.listeners(EventKind::Quit) == 0 {
            return;
        }
        self.events.player_quit(&self.actor());
    }

    /// `true` si un plugin cancela la rotura.
    fn break_cancelled(&self, position: BlockCoord, state: i32) -> bool {
        if self.events.listeners(EventKind::BlockBreak) == 0 {
            return false;
        }
        let mut event = BlockChange {
            player: self.actor(),
            x: position.x,
            y: position.y,
            z: position.z,
            state,
            cancelled: false,
        };
        self.events.block_break(&mut event);
        event.cancelled
    }

    /// `true` si un plugin cancela la colocación.
    fn place_cancelled(&self, position: BlockCoord, state: i32) -> bool {
        if self.events.listeners(EventKind::BlockPlace) == 0 {
            return false;
        }
        let mut event = BlockChange {
            player: self.actor(),
            x: position.x,
            y: position.y,
            z: position.z,
            state,
            cancelled: false,
        };
        self.events.block_place(&mut event);
        event.cancelled
    }

    /// `true` si un plugin se queda el chat.
    fn chat_cancelled(&self, message: &str) -> bool {
        if self.events.listeners(EventKind::Chat) == 0 {
            return false;
        }
        let mut event = ChatLine {
            player: self.actor(),
            message: message.to_owned(),
            cancelled: false,
        };
        self.events.chat(&mut event);
        event.cancelled
    }

    /// `true` si un plugin se queda el comando.
    fn command_cancelled(&self, line: &str) -> bool {
        if self.events.listeners(EventKind::Command) == 0 {
            return false;
        }
        let mut event = ChatLine {
            player: self.actor(),
            message: line.to_owned(),
            cancelled: false,
        };
        self.events.command(&mut event);
        event.cancelled
    }

    /// Ajusta el daño o lo anula. Sin oyentes devuelve el mismo valor.
    fn damage_event(&self, victim: i32, attacker: Option<i32>, amount: f32) -> Option<f32> {
        if self.events.listeners(EventKind::Damage) == 0 {
            return Some(amount);
        }
        let mut event = DamageHit {
            victim,
            attacker,
            amount,
            cancelled: false,
        };
        self.events.damage(&mut event);
        if event.cancelled {
            None
        } else {
            Some(event.amount.max(0.0))
        }
    }

    fn plugin_message_event(&self, channel: &str, data: &[u8]) {
        if self.events.listeners(EventKind::PluginMessage) == 0 {
            return;
        }
        self.events.plugin_message(&PluginMessage {
            player: self.actor(),
            channel: channel.to_owned(),
            data: data.to_vec(),
        });
    }
}
