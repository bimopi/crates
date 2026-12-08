//! Tipos de daño (`data/minecraft/damage_type`) y las etiquetas que deciden cómo se
//! aplican (`tags/damage_type`).

/// Causa del daño. El nombre es el id del registro `minecraft:damage_type`, que viaja
/// en `ClientboundDamageEventPacket` (el índice se busca en el catálogo sincronizado).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageKind {
    PlayerAttack,
    MobAttack,
    Arrow,
    Thrown,
    Explosion,
    PlayerExplosion,
    Fall,
    EnderPearl,
    Drown,
    Lava,
    OnFire,
    InFire,
    Starve,
    OutOfWorld,
    Magic,
    IndirectMagic,
    DragonBreath,
    Wither,
    Generic,
    FlyIntoWall,
}

impl DamageKind {
    pub fn registry_name(self) -> &'static str {
        match self {
            Self::PlayerAttack => "minecraft:player_attack",
            Self::MobAttack => "minecraft:mob_attack",
            Self::Arrow => "minecraft:arrow",
            Self::Thrown => "minecraft:thrown",
            Self::Explosion => "minecraft:explosion",
            Self::PlayerExplosion => "minecraft:player_explosion",
            Self::Fall => "minecraft:fall",
            Self::EnderPearl => "minecraft:ender_pearl",
            Self::Drown => "minecraft:drown",
            Self::Lava => "minecraft:lava",
            Self::OnFire => "minecraft:on_fire",
            Self::InFire => "minecraft:in_fire",
            Self::Starve => "minecraft:starve",
            Self::OutOfWorld => "minecraft:out_of_world",
            Self::Magic => "minecraft:magic",
            Self::IndirectMagic => "minecraft:indirect_magic",
            Self::DragonBreath => "minecraft:dragon_breath",
            Self::Wither => "minecraft:wither",
            Self::Generic => "minecraft:generic",
            Self::FlyIntoWall => "minecraft:fly_into_wall",
        }
    }

    /// `#minecraft:bypasses_armor`.
    pub fn bypasses_armor(self) -> bool {
        matches!(
            self,
            Self::OnFire
                | Self::Drown
                | Self::Generic
                | Self::Wither
                | Self::Starve
                | Self::Fall
                | Self::EnderPearl
                | Self::Magic
                | Self::IndirectMagic
                | Self::DragonBreath
                | Self::OutOfWorld
                | Self::FlyIntoWall
        )
    }

    /// `#minecraft:bypasses_shield`: lo que no lleva armadura y además fuego y lava.
    pub fn bypasses_shield(self) -> bool {
        self.bypasses_armor() || matches!(self, Self::InFire | Self::Lava)
    }

    /// `#minecraft:bypasses_resistance` y `#minecraft:bypasses_effects` (el vacío).
    pub fn bypasses_resistance(self) -> bool {
        matches!(self, Self::OutOfWorld)
    }

    /// `#minecraft:is_fire`: la resistencia al fuego lo anula.
    pub fn is_fire(self) -> bool {
        matches!(self, Self::Lava | Self::OnFire | Self::InFire)
    }

    /// `#minecraft:no_knockback`.
    pub fn no_knockback(self) -> bool {
        !matches!(
            self,
            Self::PlayerAttack | Self::MobAttack | Self::Arrow | Self::Thrown
        )
    }

    /// `#minecraft:is_explosion`.
    pub fn is_explosion(self) -> bool {
        matches!(self, Self::Explosion | Self::PlayerExplosion)
    }

    /// `#minecraft:is_projectile`.
    pub fn is_projectile(self) -> bool {
        matches!(self, Self::Arrow | Self::Thrown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tags_follow_the_data_pack() {
        assert!(DamageKind::Fall.bypasses_armor());
        assert!(!DamageKind::PlayerAttack.bypasses_armor());
        assert!(DamageKind::Lava.bypasses_shield());
        assert!(!DamageKind::Lava.bypasses_armor());
        assert!(!DamageKind::Arrow.bypasses_shield());
        assert!(DamageKind::Explosion.no_knockback());
        assert!(!DamageKind::MobAttack.no_knockback());
        assert!(DamageKind::OnFire.is_fire());
        assert_eq!(
            DamageKind::PlayerAttack.registry_name(),
            "minecraft:player_attack"
        );
    }

    #[test]
    fn every_kind_exists_in_the_data_pack() {
        let Some(root) = crate::adapters::data_pack::game_data_dir() else {
            return;
        };
        let root = root.join("damage_type");
        if !root.is_dir() {
            return;
        }
        for kind in [
            DamageKind::PlayerAttack,
            DamageKind::MobAttack,
            DamageKind::Arrow,
            DamageKind::Thrown,
            DamageKind::Explosion,
            DamageKind::PlayerExplosion,
            DamageKind::Fall,
            DamageKind::EnderPearl,
            DamageKind::Drown,
            DamageKind::Lava,
            DamageKind::OnFire,
            DamageKind::InFire,
            DamageKind::Starve,
            DamageKind::OutOfWorld,
            DamageKind::Magic,
            DamageKind::IndirectMagic,
            DamageKind::DragonBreath,
            DamageKind::Wither,
            DamageKind::Generic,
            DamageKind::FlyIntoWall,
        ] {
            let name = kind.registry_name().trim_start_matches("minecraft:");
            assert!(root.join(format!("{name}.json")).is_file(), "{name}");
        }
    }
}
