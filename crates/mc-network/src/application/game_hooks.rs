//! Los ganchos de comandos (`CommandHooks`) del servidor: `/effect` y `/xp` con los
//! efectos y la experiencia de la fase 3, y `/enchant` con los encantamientos de la
//! fase 6. `/summon` no pasa por aquí: el comando ya invoca las criaturas de la fase 3
//! (pasivas y hostiles) y solo llama al gancho con lo que no existe.
//!
//! Los efectos, la experiencia y la pila de la mano viven en la sesión de cada
//! jugador, así que el gancho valida lo que puede saber aquí (que el efecto o el
//! encantamiento existan, el nivel máximo) y manda una `PlayerOrder` a cada objetivo;
//! su sesión la aplica en la siguiente vuelta del bucle. `/xp query` lee lo que la
//! sesión apunta en el `ServerHub` cada vez que manda la barra de experiencia.
//!
//! Diferencia con vanilla: si el objeto de la mano no admite el encantamiento, el
//! comando ya contestó con éxito; la sesión se lo dice solo al jugador afectado.

use mc_commands::domain::error::CommandError;
use mc_commands::domain::text::Text;

use super::hub::{PlayerOrder, ServerHub};
use crate::domain::effects::Effect;
use crate::domain::enchanting::EnchantmentRegistry;
use crate::ports::server_admin::{CommandHooks, HookTarget};

/// `MobEffectInstance.INFINITE_DURATION`.
const INFINITE: i32 = -1;
/// Duración por defecto de `/effect give` sin segundos: 30 s.
const DEFAULT_SECONDS: i32 = 30;

pub struct GameHooks {
    hub: &'static ServerHub,
    enchantments: &'static EnchantmentRegistry,
}

impl GameHooks {
    pub fn new(hub: &'static ServerHub, enchantments: &'static EnchantmentRegistry) -> Self {
        Self { hub, enchantments }
    }

    fn effect(name: &str) -> Result<Effect, CommandError> {
        Effect::from_name(name.strip_prefix("minecraft:").unwrap_or(name)).ok_or_else(|| {
            CommandError::translated(
                "argument.resource.not_found",
                vec![
                    Text::literal(name.to_owned()),
                    Text::literal("minecraft:mob_effect"),
                ],
            )
        })
    }

    fn order_all(&self, targets: &[HookTarget], order: impl Fn() -> PlayerOrder) -> usize {
        targets
            .iter()
            .filter(|target| self.hub.order(target.entity_id, order()))
            .count()
    }
}

fn effect_text(effect: Effect) -> Text {
    let name = effect.name().unwrap_or("unknown");
    Text::key(format!("effect.minecraft.{name}"))
}

fn single_or_multiple(
    targets: &[HookTarget],
    single: &str,
    multiple: &str,
    first: Vec<Text>,
) -> Text {
    let mut args = first;
    if let [only] = targets {
        args.push(Text::literal(only.name.clone()));
        Text::translatable(single, args)
    } else {
        args.push(Text::literal(targets.len().to_string()));
        Text::translatable(multiple, args)
    }
}

impl CommandHooks for GameHooks {
    fn effect_give(
        &self,
        targets: &[HookTarget],
        effect: &str,
        seconds: Option<i32>,
        amplifier: i32,
        hide_particles: bool,
    ) -> Result<Text, CommandError> {
        let effect = Self::effect(effect)?;
        let ticks = match seconds {
            Some(INFINITE) => INFINITE,
            // `EffectCommands.computeDurationInTicks`: los efectos instantáneos reciben tics directos.
            Some(seconds) if effect.is_instant() => seconds,
            Some(seconds) => seconds.saturating_mul(20),
            None if effect.is_instant() => 1,
            None => DEFAULT_SECONDS * 20,
        };
        let given = self.order_all(targets, || PlayerOrder::EffectGive {
            effect: effect.0,
            ticks,
            amplifier,
            particles: !hide_particles,
        });
        if given == 0 {
            return Err(CommandError::translated(
                "commands.effect.give.failed",
                Vec::new(),
            ));
        }
        Ok(single_or_multiple(
            targets,
            "commands.effect.give.success.single",
            "commands.effect.give.success.multiple",
            vec![effect_text(effect)],
        ))
    }

    fn effect_clear(
        &self,
        targets: &[HookTarget],
        effect: Option<&str>,
    ) -> Result<Text, CommandError> {
        let effect = effect.map(Self::effect).transpose()?;
        let cleared = self.order_all(targets, || PlayerOrder::EffectClear {
            effect: effect.map(|effect| effect.0),
        });
        if cleared == 0 {
            let key = if effect.is_some() {
                "commands.effect.clear.specific.failed"
            } else {
                "commands.effect.clear.everything.failed"
            };
            return Err(CommandError::translated(key, Vec::new()));
        }
        Ok(match effect {
            Some(effect) => single_or_multiple(
                targets,
                "commands.effect.clear.specific.success.single",
                "commands.effect.clear.specific.success.multiple",
                vec![effect_text(effect)],
            ),
            None => single_or_multiple(
                targets,
                "commands.effect.clear.everything.success.single",
                "commands.effect.clear.everything.success.multiple",
                Vec::new(),
            ),
        })
    }

    fn experience(
        &self,
        targets: &[HookTarget],
        amount: i32,
        levels: bool,
        set: bool,
    ) -> Result<Text, CommandError> {
        self.order_all(targets, || PlayerOrder::Experience {
            amount,
            levels,
            set,
        });
        let kind = if levels { "levels" } else { "points" };
        let action = if set { "set" } else { "add" };
        Ok(single_or_multiple(
            targets,
            &format!("commands.experience.{action}.{kind}.success.single"),
            &format!("commands.experience.{action}.{kind}.success.multiple"),
            vec![Text::literal(amount.to_string())],
        ))
    }

    fn experience_query(
        &self,
        target: &HookTarget,
        levels: bool,
    ) -> Result<(Text, i32), CommandError> {
        let info = self.hub.player(target.entity_id).ok_or_else(|| {
            CommandError::translated("argument.entity.notfound.player", Vec::new())
        })?;
        let (key, value) = if levels {
            ("commands.experience.query.levels", info.xp_level)
        } else {
            ("commands.experience.query.points", info.xp_points)
        };
        Ok((
            Text::translatable(
                key,
                vec![
                    Text::literal(target.name.clone()),
                    Text::literal(value.to_string()),
                ],
            ),
            value,
        ))
    }

    fn enchant(
        &self,
        targets: &[HookTarget],
        enchantment: &str,
        level: i32,
    ) -> Result<Text, CommandError> {
        let Some(def) = self.enchantments.get(enchantment) else {
            return Err(CommandError::translated(
                "argument.resource.not_found",
                vec![
                    Text::literal(enchantment.to_owned()),
                    Text::literal("minecraft:enchantment"),
                ],
            ));
        };
        if level > def.max_level {
            return Err(CommandError::translated(
                "commands.enchant.failed.level",
                vec![
                    Text::literal(level.to_string()),
                    Text::literal(def.max_level.to_string()),
                ],
            ));
        }
        let name = def.name.clone();
        let sent = self.order_all(targets, || PlayerOrder::Enchant {
            enchantment: name.clone(),
            level,
        });
        if sent == 0 {
            return Err(CommandError::translated(
                "commands.enchant.failed",
                Vec::new(),
            ));
        }
        let bare = name.strip_prefix("minecraft:").unwrap_or(&name);
        Ok(single_or_multiple(
            targets,
            "commands.enchant.success.single",
            "commands.enchant.success.multiple",
            vec![Text::key(format!("enchantment.minecraft.{bare}"))],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::hub::{PlayerInfo, ServerConfig};
    use crate::domain::Uuid;

    fn hub_with_player() -> (&'static ServerHub, std::sync::mpsc::Receiver<PlayerOrder>) {
        let hub: &'static ServerHub = Box::leak(Box::new(ServerHub::new(ServerConfig::default())));
        let inbox = hub.join(PlayerInfo {
            entity_id: 7,
            uuid: Uuid::from_u128(7),
            name: "Ana".to_owned(),
            game_mode: 0,
            latency: 0,
            address: None,
            subscription: 7,
            xp_level: 3,
            xp_points: 5,
        });
        (hub, inbox)
    }

    fn ana() -> Vec<HookTarget> {
        vec![HookTarget {
            entity_id: 7,
            name: "Ana".to_owned(),
        }]
    }

    #[test]
    fn effect_and_xp_become_orders_for_the_session() {
        let (hub, inbox) = hub_with_player();
        let enchantments: &'static EnchantmentRegistry = Box::leak(Box::default());
        let hooks = GameHooks::new(hub, enchantments);
        hooks
            .effect_give(&ana(), "minecraft:speed", None, 1, false)
            .expect("efecto");
        assert!(matches!(
            inbox.try_recv(),
            Ok(PlayerOrder::EffectGive {
                effect: 0,
                ticks: 600,
                amplifier: 1,
                particles: true
            })
        ));
        assert!(hooks
            .effect_give(&ana(), "minecraft:nada", None, 0, false)
            .is_err());
        hooks.experience(&ana(), 4, true, false).expect("xp");
        assert!(matches!(
            inbox.try_recv(),
            Ok(PlayerOrder::Experience {
                amount: 4,
                levels: true,
                set: false
            })
        ));
        let (_, levels) = hooks.experience_query(&ana()[0], true).expect("consulta");
        assert_eq!(levels, 3);
        let (_, points) = hooks.experience_query(&ana()[0], false).expect("consulta");
        assert_eq!(points, 5);
        // Sin el encantamiento en el registro, falla como un recurso desconocido.
        assert!(hooks.enchant(&ana(), "minecraft:sharpness", 1).is_err());
    }
}
