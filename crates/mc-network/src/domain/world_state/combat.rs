// Combate en el mundo: golpes a criaturas, proyectiles en vuelo, orbes de experiencia
// y la luz que miran los monstruos para aparecer. Va en un archivo aparte para no
// mezclarse con el resto del mundo; comparte los campos privados vía `include!`.

use super::combat::damage::DamageKind;
use super::combat::rules::{self as combat_rules, HurtVerdict};
use super::experience::{self as xp, ExperienceOrb};
use super::mobs::{Blame, MobDeath, MobTarget, Temper};
use super::projectiles::{self, Impact, Projectile, ProjectileKind, Shooter};

/// Estado del combate que vive en el mundo.
#[derive(Debug, Default)]
pub struct CombatWorld {
    projectiles: Vec<Projectile>,
    orbs: Vec<ExperienceOrb>,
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
    /// Perlas que llegaron: `(lanzador, destino)`.
    pub pearls: Vec<(i32, (f64, f64, f64))>,
    /// Pollitos que salieron de un huevo.
    pub chicks: Vec<Mob>,
    /// Bolas de nieve y huevos que se rompieron: `(id, posición)`.
    pub shattered: Vec<(i32, (f64, f64, f64))>,
    /// Flechas que se clavaron en un bloque.
    pub stuck: Vec<Projectile>,
}

/// Lo que hicieron los orbes en un tic.
#[derive(Debug, Default, Clone)]
pub struct OrbEvents {
    pub moved: Vec<ExperienceOrb>,
    pub removed: Vec<i32>,
}

impl WorldState {
    // ---------- Luz para la aparición ----------

    /// Luz del cielo y de bloques en una casilla. Con caché, la propagada; sin ella, la
    /// columna. `None` si el terreno de ese chunk no está cargado.
    pub fn light_levels_at(&mut self, position: BlockCoord) -> Option<(u8, u8)> {
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
        if !self.terrain.contains_key(&chunk) {
            return None;
        }
        // La misma regla que el tic de bloques: sin caché no se propaga el chunk entero.
        Some(self.light_at(position))
    }

    /// ¿Ve el cielo esta casilla? (Ningún bloque sólido encima en su columna.)
    pub fn sees_sky(&self, position: BlockCoord) -> bool {
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
        match self.terrain.get(&chunk) {
            Some(terrain) => {
                let column = terrain.column(position.x, position.z);
                position.y > column.sky_top
                    && (position.y..position.y + 24).all(|y| {
                        let state = self.block_state(BlockCoord::new(position.x, y, position.z));
                        state == BLOCK_STATE_AIR || fluid::is_fluid(state) || super::foliage::passes_through(state)
                    })
            }
            None => false,
        }
    }

    // ---------- Criaturas golpeadas ----------

    /// Una criatura viva por su id.
    pub fn mob(&self, entity_id: i32) -> Option<Mob> {
        self.mobs
            .iter()
            .find(|mob| mob.entity_id == entity_id && mob.is_alive())
            .copied()
    }

    /// Criaturas vivas cuyo cuerpo está a menos de `reach` del punto.
    pub fn mobs_near(&self, at: (f64, f64, f64), reach: f64) -> Vec<Mob> {
        self.mobs
            .iter()
            .filter(|mob| mob.is_alive() && mob.within(at, reach))
            .copied()
            .collect()
    }

    /// `LivingEntity.hurtServer` para una criatura: invulnerabilidad, armadura, enfado o
    /// pánico, empuje y muerte. `None` si no existe o ya está muriendo.
    pub fn hurt_mob(&mut self, entity_id: i32, hit: MobHit) -> Option<MobHurt> {
        let index = self
            .mobs
            .iter()
            .position(|mob| mob.entity_id == entity_id && mob.is_alive())?;
        let mut mob = self.mobs[index];
        if mob.kind == MobKind::Enderman && hit.kind.is_projectile() {
            // Los enderman no se dejan tocar por proyectiles: se van a otra parte.
            let teleported = self.teleport_randomly(&mut mob);
            self.mobs[index] = mob;
            return Some(MobHurt {
                mob,
                full: false,
                dealt: 0.0,
                died: false,
                teleported,
            });
        }
        let stats = mob.kind.stats();
        let mut damage = hit.damage.max(0.0);
        if !hit.kind.bypasses_armor() && stats.armor > 0.0 {
            damage = combat_rules::after_armor(
                damage,
                &super::combat::armor::ArmorTotals {
                    defense: stats.armor,
                    toughness: 0.0,
                    knockback_resistance: 0.0,
                },
            );
        }
        let (dealt, full) = match mob.hurt.judge(damage) {
            HurtVerdict::Full(amount) => (amount, true),
            HurtVerdict::Partial(amount) => (amount, false),
            HurtVerdict::Ignored => {
                return Some(MobHurt {
                    mob,
                    full: false,
                    dealt: 0.0,
                    died: false,
                    teleported: false,
                })
            }
        };
        if hit.ignite_ticks > 0 {
            mob.fire_ticks = mob.fire_ticks.max(hit.ignite_ticks);
        }
        mob.health -= dealt;
        if let Some(player) = hit.player {
            mob.blame = Some(Blame {
                player,
                ticks: mobs::PLAYER_MEMORY_TICKS,
            });
            match stats.temper {
                Temper::Passive => mob.panic_ticks = mobs::PANIC_TICKS,
                Temper::Neutral | Temper::Hostile => {
                    mob.provoked_by = Some(player);
                    mob.target = Some(player);
                }
            }
        } else if stats.temper == Temper::Passive && dealt > 0.0 {
            mob.panic_ticks = mobs::PANIC_TICKS;
        }
        if full && !hit.kind.no_knockback() {
            let (xd, zd) = match hit.source {
                Some((sx, _, sz)) => (sx - mob.x, sz - mob.z),
                None => (0.0, 0.0),
            };
            mob.velocity = combat_rules::knockback(
                mob.velocity,
                mob.on_ground,
                combat_rules::BASE_KNOCKBACK,
                xd,
                zd,
                0.0,
            );
        }
        if let Some((power, (px, pz))) = hit.extra_push {
            mob.velocity = combat_rules::knockback(mob.velocity, mob.on_ground, power, px, pz, 0.0);
        }
        mob.on_ground = false;
        let died = mob.health <= 0.0;
        if died {
            mob.health = 0.0;
            mob.dying = Some(0);
            mob.velocity = (0.0, mob.velocity.1, 0.0);
            let killer = mob.blame.map(|blame| blame.player);
            self.combat.pending_deaths.push(MobDeath { mob, killer });
        }
        self.mobs[index] = mob;
        Some(MobHurt {
            mob,
            full,
            dealt,
            died,
            teleported: false,
        })
    }

    /// `EnderMan.teleport`: busca suelo libre a menos de 32 bloques (16 intentos).
    fn teleport_randomly(&mut self, mob: &mut Mob) -> bool {
        for _ in 0..16 {
            let x = mob.x + (self.random_unit() - 0.5) * 64.0;
            let z = mob.z + (self.random_unit() - 0.5) * 64.0;
            let y = mob.y + ((self.random_unit() * 64.0) as i32 - 32) as f64;
            if let Some(floor) = self.floor_near(x.floor() as i32, y.floor() as i32, z.floor() as i32, 3) {
                mob.x = x.floor() + 0.5;
                mob.y = f64::from(floor);
                mob.z = z.floor() + 0.5;
                mob.velocity = (0.0, 0.0, 0.0);
                return true;
            }
        }
        false
    }

    /// Una casilla con aire para un cuerpo de 3 de alto y suelo sólido debajo, buscando
    /// hacia abajo desde `y` como mucho `depth` bloques.
    fn floor_near(&self, x: i32, y: i32, z: i32, depth: i32) -> Option<i32> {
        let chunk = (x.div_euclid(16), z.div_euclid(16));
        if !self.terrain.contains_key(&chunk) {
            return None;
        }
        for feet in (y - depth..=y).rev() {
            let at = |dy: i32| BlockCoord::new(x, feet + dy, z);
            if self.blocks_movement(at(-1))
                && !self.blocks_movement(at(0))
                && !self.blocks_movement(at(1))
                && !self.blocks_movement(at(2))
                && !fluid::is_fluid(self.block_state(at(0)))
            {
                return Some(feet);
            }
        }
        None
    }

    /// Saca las muertes pendientes para anunciarlas y repartir el botín.
    pub(crate) fn take_pending_deaths(&mut self) -> Vec<MobDeath> {
        std::mem::take(&mut self.combat.pending_deaths)
    }

    // ---------- Proyectiles ----------

    pub fn spawn_projectile(&mut self, projectile: Projectile) {
        self.combat.projectiles.push(projectile);
    }

    pub fn projectiles(&self) -> &[Projectile] {
        &self.combat.projectiles
    }

    /// Avanza un tic los proyectiles: vuelan, se clavan o tocan a un jugador o criatura.
    /// `players` son los jugadores a los que pueden dar (los vulnerables).
    pub fn step_projectiles(&mut self, players: &[MobTarget], mut allocate: impl FnMut() -> i32) -> ProjectileEvents {
        let mut events = ProjectileEvents::default();
        let mut kept = Vec::with_capacity(self.combat.projectiles.len());
        for mut projectile in std::mem::take(&mut self.combat.projectiles) {
            let shooter = projectile.shooter.entity_id();
            let young = projectile.age < 5;
            let impact = {
                let mobs = &self.mobs;
                projectiles::step(
                    &mut projectile,
                    |cell| self.blocks_movement(cell),
                    |at| {
                        let skip = |id: i32| young && Some(id) == shooter;
                        if let Some(player) = players.iter().find(|player| {
                            player.vulnerable
                                && !skip(player.entity_id)
                                && !player.y.is_nan()
                                && (at.0 - player.x).abs() <= 0.3 + 0.15
                                && (at.2 - player.z).abs() <= 0.3 + 0.15
                                && at.1 >= player.y - 0.15
                                && at.1 <= player.y + 1.8 + 0.15
                        }) {
                            return Some(player.entity_id);
                        }
                        mobs.iter()
                            .find(|mob| mob.is_alive() && !skip(mob.entity_id) && mob.within(at, 0.15))
                            .map(|mob| mob.entity_id)
                    },
                )
            };
            match impact {
                Impact::None => {
                    let lifetime = if projectile.in_ground {
                        projectiles::ARROW_GROUND_LIFE
                    } else {
                        projectiles::MAX_FLIGHT_TICKS
                    };
                    if projectile.age > lifetime || projectile.y < f64::from(MIN_Y - 64) {
                        events.removed.push(projectile.entity_id);
                    } else {
                        if !projectile.in_ground {
                            events.moved.push(projectile);
                        }
                        kept.push(projectile);
                    }
                }
                Impact::Block(at) => match projectile.kind {
                    ProjectileKind::Arrow => {
                        projectile.in_ground = true;
                        projectile.velocity = (0.0, 0.0, 0.0);
                        projectile.age = 0;
                        events.stuck.push(projectile);
                        kept.push(projectile);
                    }
                    kind => {
                        self.land_throwable(kind, &projectile, at, &mut events, &mut allocate);
                        events.removed.push(projectile.entity_id);
                    }
                },
                Impact::Entity(target, at) => {
                    let roll = self.random_unit();
                    let mut damage = match projectile.kind {
                        ProjectileKind::Arrow => projectile.arrow_damage(roll),
                        _ => 0.0,
                    };
                    damage += projectile.enchant_damage;
                    let kind = match projectile.kind {
                        ProjectileKind::Arrow => DamageKind::Arrow,
                        _ => DamageKind::Thrown,
                    };
                    if players.iter().any(|player| player.entity_id == target) {
                        events.player_hits.push(PlayerHit {
                            player: target,
                            projectile,
                            damage,
                        });
                    } else {
                        let mut hit = MobHit::new(damage, kind);
                        if let Shooter::Player(id) = projectile.shooter {
                            hit.player = Some(id);
                        }
                        hit.source = Some((at.0 - projectile.velocity.0, at.1, at.2 - projectile.velocity.2));
                        if projectile.punch > 0 {
                            let (vx, _, vz) = projectile.velocity;
                            hit.extra_push = Some((
                                super::combat::enchantments::knockback_power(projectile.punch),
                                (-vx, -vz),
                            ));
                        }
                        hit.ignite_ticks = projectile.ignite_ticks;
                        if let Some(hurt) = self.hurt_mob(target, hit) {
                            events.mob_hits.push(hurt);
                        }
                    }
                    if projectile.kind != ProjectileKind::Arrow {
                        self.land_throwable(projectile.kind, &projectile, at, &mut events, &mut allocate);
                    }
                    events.removed.push(projectile.entity_id);
                }
            }
        }
        self.combat.projectiles = kept;
        events
    }

    /// Lo que hace al romperse una bola de nieve, un huevo o una perla.
    fn land_throwable(
        &mut self,
        kind: ProjectileKind,
        projectile: &Projectile,
        at: (f64, f64, f64),
        events: &mut ProjectileEvents,
        allocate: &mut impl FnMut() -> i32,
    ) {
        match kind {
            ProjectileKind::EnderPearl => {
                if let Shooter::Player(owner) = projectile.shooter {
                    events.pearls.push((owner, at));
                }
            }
            ProjectileKind::Egg => {
                // `ThrownEgg.onHit`: 1/8 sale un pollito, y de esos 1/32 salen cuatro.
                if self.random_unit() < 1.0 / 8.0 {
                    let count = if self.random_unit() < 1.0 / 32.0 { 4 } else { 1 };
                    for _ in 0..count {
                        let mut chick = Mob::new(allocate(), MobKind::Chicken, at.0, at.1.floor(), at.2);
                        chick.age = mobs::BABY_AGE;
                        chick.persistent = true;
                        self.mobs.push(chick);
                        events.chicks.push(chick);
                    }
                }
                events.shattered.push((projectile.entity_id, at));
            }
            _ => events.shattered.push((projectile.entity_id, at)),
        }
    }

    /// Flechas clavadas que se pueden recoger junto a los pies del jugador; se quitan.
    pub fn take_arrows_near(&mut self, feet: (f64, f64, f64)) -> Vec<i32> {
        let mut taken = Vec::new();
        self.combat.projectiles.retain(|projectile| {
            let close = projectile.in_ground
                && projectile.pickup
                && (projectile.x - feet.0).abs() <= 1.3
                && (projectile.z - feet.2).abs() <= 1.3
                && projectile.y >= feet.1 - 0.5
                && projectile.y <= feet.1 + 2.3;
            if close {
                taken.push(projectile.entity_id);
            }
            !close
        });
        taken
    }

    // ---------- Orbes de experiencia ----------

    /// Reparte `amount` puntos en orbes en ese punto (`ExperienceOrb.award`).
    pub fn award_experience(
        &mut self,
        at: (f64, f64, f64),
        amount: i32,
        mut allocate: impl FnMut() -> i32,
    ) -> Vec<ExperienceOrb> {
        let mut out = Vec::new();
        for value in xp::split_into_orbs(amount) {
            let mut orb = ExperienceOrb::new(allocate(), value, at.0, at.1, at.2);
            orb.vx = (self.random_unit() * 0.2 - 0.1) * 2.0;
            orb.vz = (self.random_unit() * 0.2 - 0.1) * 2.0;
            self.combat.orbs.push(orb);
            out.push(orb);
        }
        out
    }

    pub fn orbs(&self) -> &[ExperienceOrb] {
        &self.combat.orbs
    }

    /// Avanza un tic los orbes hacia el jugador más cercano. Los que caducan se quitan.
    pub fn step_orbs(&mut self, players: &[MobTarget]) -> OrbEvents {
        let mut events = OrbEvents::default();
        let mut orbs = std::mem::take(&mut self.combat.orbs);
        orbs.retain_mut(|orb| {
            let nearest = players
                .iter()
                .filter(|player| player.vulnerable && !player.y.is_nan())
                .map(|player| player.position())
                .min_by(|a, b| {
                    let da = (a.0 - orb.x).powi(2) + (a.1 - orb.y).powi(2) + (a.2 - orb.z).powi(2);
                    let db = (b.0 - orb.x).powi(2) + (b.1 - orb.y).powi(2) + (b.2 - orb.z).powi(2);
                    da.total_cmp(&db)
                });
            let (fx, fy, fz) = (orb.x.floor() as i32, orb.y.floor() as i32, orb.z.floor() as i32);
            let floor = (0..3)
                .map(|down| fy - down)
                .find(|y| self.blocks_movement(BlockCoord::new(fx, *y, fz)))
                .map(|y| f64::from(y + 1));
            let before = (orb.x, orb.y, orb.z);
            orb.step(nearest, floor);
            if orb.age > xp::ORB_LIFETIME_TICKS || orb.y < f64::from(MIN_Y - 64) {
                events.removed.push(orb.entity_id);
                return false;
            }
            if (orb.x, orb.y, orb.z) != before {
                events.moved.push(*orb);
            }
            true
        });
        self.combat.orbs = orbs;
        events
    }

    /// Orbes que toca el jugador: se quitan y se devuelven para sumar su valor.
    pub fn take_orbs_touching(&mut self, feet: (f64, f64, f64), limit: usize) -> Vec<ExperienceOrb> {
        let mut taken = Vec::new();
        self.combat.orbs.retain(|orb| {
            if taken.len() < limit && orb.touches(feet) {
                taken.push(*orb);
                false
            } else {
                true
            }
        });
        taken
    }

    /// Entero al azar en `0..len` del generador del mundo (para el botín y la experiencia).
    pub(crate) fn roll(&mut self, len: usize) -> usize {
        self.random_index(len.max(1))
    }

    /// Normal estándar para la desviación de los disparos (Box-Muller sobre el xorshift).
    pub(crate) fn random_gaussian(&mut self) -> f64 {
        let u1 = self.random_unit().max(1e-12);
        let u2 = self.random_unit();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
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
