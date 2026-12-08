use super::combat::rules::{self as combat_rules, HurtVerdict};
use super::experience::{self as xp, ExperienceOrb};
use super::mobs::{Blame, MobDeath, MobTarget, Temper};
use super::projectiles::{self, Impact, Projectile, ProjectileKind, Shooter};
// Combate en el mundo: golpes a criaturas, proyectiles en vuelo, orbes de experiencia
// y la luz que miran los monstruos para aparecer. Va en un archivo aparte para no
// mezclarse con el resto del mundo; comparte los campos privados vía `include!`.

use super::combat::damage::DamageKind;

/// Estado del combate que vive en el mundo.
#[derive(Debug, Default)]
pub struct CombatWorld {
    projectiles: Vec<Projectile>,
    orbs: Vec<ExperienceOrb>,
    fireworks: Vec<projectiles::AttachedFirework>,
    /// Muertes aún sin anunciar ni repartir su botín (las recoge el tic de criaturas).
    pending_deaths: Vec<MobDeath>,
}

/// Un golpe a una criatura.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobHit {
    pub damage: f32,
    pub kind: DamageKind,
    /// Jugador responsable (para el botín, la experiencia y el enfado).
    pub player: Option<i32>,
    /// Desde dónde llega, para el empuje.
    pub source: Option<(f64, f64, f64)>,
    /// Empuje extra en la dirección del golpe (`causeExtraKnockback`): fuerza y dirección.
    pub extra_push: Option<(f64, (f64, f64))>,
    /// Tics de fuego del golpe (Aspecto ígneo o Llama).
    pub ignite_ticks: i32,
}

impl MobHit {
    pub fn new(damage: f32, kind: DamageKind) -> Self {
        Self {
            damage,
            kind,
            player: None,
            source: None,
            extra_push: None,
            ignite_ticks: 0,
        }
    }
}

/// Lo que pasó al golpear a una criatura.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobHurt {
    pub mob: Mob,
    /// Golpe completo: animación, empuje y sonido de herida.
    pub full: bool,
    /// Daño que llegó a la vida.
    pub dealt: f32,
    pub died: bool,
    /// El enderman esquivó el proyectil teletransportándose.
    pub teleported: bool,
}

/// Una entidad tocada por un proyectil en el tic.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerHit {
    pub player: i32,
    pub projectile: Projectile,
    pub damage: f32,
}

/// Lo que hicieron los proyectiles en un tic.
#[derive(Debug, Default, Clone)]
pub struct ProjectileEvents {
    pub moved: Vec<Projectile>,
    pub removed: Vec<i32>,
    /// Proyectiles que dieron a un jugador: la sesión de ese jugador aplica el daño.
    pub player_hits: Vec<PlayerHit>,
    /// Criaturas golpeadas por un proyectil.
    pub mob_hits: Vec<MobHurt>,
    /// Criaturas nacidas por un proyectil (pollito de huevo, endermite de perla o shulker duplicado).
    pub spawned_mobs: Vec<Mob>,
    /// Perlas que llegaron: `(lanzador, destino)`.
    pub pearls: Vec<(i32, (f64, f64, f64))>,
    /// Perlas que cruzaron una puerta del End: `(lanzador, celda de la puerta)`.
    pub pearl_gateways: Vec<(i32, BlockCoord)>,
    /// Pollitos que salieron de un huevo.
    pub chicks: Vec<Mob>,
    /// Bolas de nieve y huevos que se rompieron: `(id, posición)`.
    pub shattered: Vec<(i32, (f64, f64, f64))>,
    /// Flechas que se clavaron en un bloque.
    pub stuck: Vec<Projectile>,
    /// Bloques rotos por impacto de proyectil (`chorus_flower`).
    pub broken_blocks: Vec<(BlockCoord, i32)>,
    /// Cohetes de impulso que terminaron su combustión este tic.
    pub firework_explosions: Vec<i32>,
}

/// Lo que hicieron los orbes en un tic.
#[derive(Debug, Default, Clone)]
pub struct OrbEvents {
    pub moved: Vec<ExperienceOrb>,
    pub removed: Vec<i32>,
}

#[cfg(test)]
mod combat_world_tests {
    use super::*;

    fn standing(world: &WorldState) -> f64 {
        terrain::standing_y(world.column_at(0, 0))
    }

    #[test]
    fn hitting_a_cow_hurts_it_makes_it_panic_and_kills_it_in_the_end() {
        let mut world = WorldState::grass_flat();
        let y = standing(&world);
        let cow = world.summon_mob(MobKind::Cow, BlockCoord::new(0, y as i32, 0), 50);
        let mut hit = MobHit::new(4.0, DamageKind::PlayerAttack);
        hit.player = Some(7);
        hit.source = Some((-2.0, y, 0.0));
        let hurt = world.hurt_mob(cow.entity_id, hit).unwrap();
        assert!(hurt.full);
        assert_eq!(hurt.mob.health, 6.0);
        assert!(hurt.mob.panic_ticks > 0);
        assert!(hurt.mob.velocity.0 > 0.0, "sale empujada lejos del golpe");
        // Durante la invulnerabilidad un golpe igual no cuenta.
        assert_eq!(world.hurt_mob(cow.entity_id, hit).unwrap().dealt, 0.0);
        // Uno más fuerte solo suma la diferencia.
        hit.damage = 10.0;
        let hurt = world.hurt_mob(cow.entity_id, hit).unwrap();
        assert!(hurt.died);
        assert!(world.mob(cow.entity_id).is_none(), "ya está muriendo");
        let deaths = world.take_pending_deaths();
        assert_eq!(deaths.len(), 1);
        assert_eq!(deaths[0].killer, Some(7));
    }

    #[test]
    fn zombies_have_armor_and_endermen_dodge_arrows() {
        let mut world = WorldState::grass_flat();
        let y = standing(&world) as i32;
        let zombie = world.summon_mob(MobKind::Zombie, BlockCoord::new(0, y, 0), 60);
        let hurt = world.hurt_mob(zombie.entity_id, MobHit::new(10.0, DamageKind::PlayerAttack)).unwrap();
        assert!(hurt.dealt < 10.0 && hurt.dealt > 9.0, "{}", hurt.dealt);
        let enderman = world.summon_mob(MobKind::Enderman, BlockCoord::new(4, y, 4), 61);
        let dodge = world.hurt_mob(enderman.entity_id, MobHit::new(6.0, DamageKind::Arrow)).unwrap();
        assert_eq!(dodge.dealt, 0.0);
        assert_eq!(world.mob(enderman.entity_id).unwrap().health, 40.0);
    }

    #[test]
    fn an_arrow_hits_a_mob_in_its_path_and_another_sticks_in_the_ground() {
        let mut world = WorldState::grass_flat();
        let y = standing(&world);
        let target = world.summon_mob(MobKind::Pig, BlockCoord::new(0, y as i32, 6), 70);
        let mut arrow = Projectile::new(
            71,
            ProjectileKind::Arrow,
            Shooter::Player(1),
            (0.5, y + 0.5, 0.5),
            projectiles::launch_velocity(0.0, 0.0, 3.0),
        );
        arrow.pickup = true;
        world.spawn_projectile(arrow);
        let mut hit = false;
        for _ in 0..10 {
            let events = world.step_projectiles(&[], || 99);
            if !events.mob_hits.is_empty() {
                hit = true;
                assert!(events.mob_hits[0].dealt >= 6.0);
                break;
            }
        }
        assert!(hit, "la flecha dio al cerdo");
        assert!(world.mob(target.entity_id).is_none_or(|pig| pig.health < 10.0));

        let down = Projectile::new(72, ProjectileKind::Arrow, Shooter::Player(1), (10.5, y + 3.0, 10.5), (0.0, -1.0, 0.0));
        world.spawn_projectile(Projectile { pickup: true, ..down });
        for _ in 0..10 {
            world.step_projectiles(&[], || 99);
        }
        assert!(world.projectiles().iter().any(|p| p.entity_id == 72 && p.in_ground));
        assert_eq!(world.take_arrows_near((10.5, y, 10.5)), vec![72]);
    }

    #[test]
    fn a_pearl_reports_its_landing_and_a_player_in_the_way_is_hit() {
        let mut world = WorldState::grass_flat();
        let y = standing(&world);
        world.spawn_projectile(Projectile::new(
            80,
            ProjectileKind::EnderPearl,
            Shooter::Player(3),
            (0.5, y + 2.0, 0.5),
            (0.0, -0.5, 0.0),
        ));
        let mut pearls = Vec::new();
        for _ in 0..20 {
            pearls.extend(world.step_projectiles(&[], || 99).pearls);
        }
        assert_eq!(pearls.len(), 1);
        assert_eq!(pearls[0].0, 3);

        let player = MobTarget {
            entity_id: 9,
            x: 0.5,
            y,
            z: 4.5,
            yaw: 0.0,
            pitch: 0.0,
            vulnerable: true,
        };
        world.spawn_projectile(Projectile::new(
            81,
            ProjectileKind::Arrow,
            Shooter::Mob(2),
            (0.5, y + 1.0, 0.5),
            (0.0, 0.0, 1.5),
        ));
        let mut hits = Vec::new();
        for _ in 0..5 {
            hits.extend(world.step_projectiles(&[player], || 99).player_hits);
        }
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].player, 9);
        assert!(hits[0].damage >= 3.0);
    }

    #[test]
    fn orbs_split_drift_and_are_taken_by_a_close_player() {
        let mut world = WorldState::grass_flat();
        let y = standing(&world);
        let mut next = 0;
        let orbs = world.award_experience((0.5, y + 0.5, 0.5), 10, || {
            next += 1;
            next
        });
        assert_eq!(orbs.iter().map(|orb| orb.value).sum::<i32>(), 10);
        let player = MobTarget {
            entity_id: 1,
            x: 2.0,
            y,
            z: 0.5,
            yaw: 0.0,
            pitch: 0.0,
            vulnerable: true,
        };
        for _ in 0..40 {
            world.step_orbs(&[player]);
        }
        let taken = world.take_orbs_touching((2.0, y, 0.5), 10);
        assert_eq!(taken.iter().map(|orb| orb.value).sum::<i32>(), 10);
        assert!(world.orbs().is_empty());
    }
}
include!("combat/light_levels_at_to_random_gaussian.rs");
