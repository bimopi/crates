# Fase 3: combate y criaturas

Rama `feat/fase-3-combate`. Lo que se añadió para la fase 3 del ROADMAP, cómo está
partido y lo que queda pendiente. El código sigue el corte hexagonal: reglas puras en
`domain/`, el tic y la sesión en `application/`, y el botín de vanilla detrás de un puerto.

## Dónde está cada cosa

| Pieza | Archivo |
|---|---|
| Armas (daño, velocidad, desgaste), armadura, durabilidad y tamaño de pila | `mc-network/src/domain/combat/{weapons,armor,durability}.rs` |
| Fórmulas: barra de ataque, crítico, barrido, `CombatRules`, resistencia, absorción, invulnerabilidad, empuje | `domain/combat/rules.rs` |
| Escudo (`BlocksAttacks` del escudo) | `domain/combat/shield.rs` |
| Tipos de daño y sus etiquetas del data pack | `domain/combat/damage.rs` |
| Paquetes nuevos (modelo) | `domain/combat/packets.rs` |
| Códec de esos paquetes (bytes probados) | `application/codec/packet/combat.rs` |
| Efectos, pociones de 26.3 y comida con efectos | `domain/effects.rs`, `domain/food_effects.rs` |
| Experiencia, niveles y orbes | `domain/experience.rs` |
| Criaturas: tipos y estadísticas, IA, cuerpo físico, aparición | `domain/mobs/{mod,ai,body,spawning}.rs` |
| Proyectiles | `domain/projectiles.rs` |
| Criaturas, proyectiles y orbes en el mundo | `domain/world_state/{creatures,combat}.rs` |
| Tic del mundo (criaturas, proyectiles, orbes, creeper) | `application/combat_tick.rs` |
| Combate del jugador en la sesión | `application/session/combat.rs` |
| Sonido de colocar bloques | `domain/block_sounds.rs` |
| Puerto del botín de criaturas | `ports/entity_drops.rs` (+ `BlockDrops::experience`) |
| Adaptador (tablas `entities/*`, experiencia de menas) | `mc-server/src/entity_loot.rs` |
| Botín de entidades en `mc-loot` | `mc-loot/src/domain/entity.rs`, condiciones y modificadores nuevos |

Los archivos compartidos se tocaron lo mínimo: una variante `Combat(...)` en
`ServerboundPacket` y otra en `ClientboundPacket` (un solo brazo en el decodificador,
el codificador y `Session::handle`), un campo `combat` en `Session` y en `WorldState`,
y llamadas de una línea en `survival.rs`, `inventory.rs`, `blocks.rs` y `main.rs`.

## Paquetes (ids verificados contra `GameProtocols.java`)

Del cliente: `Attack` 0x01, `Interact` 0x1a, `PlayerCommand` 0x2a (correr), `Punch` 0x2e
(el balanceo del brazo en 26.3). Al cliente: `AddEntity` con velocidad 0x01, `Animate`
0x02, `Cooldown` 0x16, `DamageEvent` 0x19, `EntityEvent` 0x22, `Explode` 0x24,
`HurtAnimation` 0x2b, `LevelEvent` 0x2f, `LevelParticles` 0x30, `PlayerCombatKill` 0x45,
`RemoveMobEffect` 0x4f, `SetEntityData` 0x65, `SetEntityMotion` 0x67, `SetExperience`
0x69, `SoundEntity` 0x76, `Sound` 0x77, `SwingAnimation` 0x7b, `UpdateMobEffect` 0x87.
`LpVec3` (velocidades) está portado bit a bit. Los sonidos van como holder directo
(por nombre), así no hace falta la tabla de ids de `SoundEvents`. Los objetos llevan
ahora los componentes `minecraft:damage` (3) y `minecraft:potion_contents` (53).

## Mecánicas

- **Golpe** (`Player.attack`): barra de ataque por arma (`20 / velocidad` tics),
  daño `base · (0,2 + barra² · 0,8)`, crítico ×1,5 cayendo sin correr, barrido de
  espada (1 de daño y empujón a las criaturas junto al objetivo), golpe de carrera
  con +0,5 de empuje, sonidos fuerte/débil/crítico/barrido/sin daño, partículas de
  daño, cansancio 0,1 y desgaste del arma (1 la espada, 2 las herramientas).
- **Daño recibido** (`Player.hurtServer`): ajuste por dificultad del daño de
  criaturas, escudo (90° de frente tras 5 tics alzado; se gasta `1 + daño` desde 3;
  un hacha lo desactiva 5 s con `Cooldown`), invulnerabilidad de 20 tics con la regla
  de la diferencia, armadura y dureza (`CombatRules`), desgaste de cada pieza
  (un cuarto del daño), Resistencia, corazones de absorción, `DamageEvent` para todos,
  flecha roja de dirección y empuje (`SetEntityMotion` al propio cliente).
- **Muerte**: `PlayerCombatKill` con el mensaje (pantalla de muerte), la experiencia
  cae en orbes (7 por nivel, hasta 100) y se quitan los efectos.
- **Durabilidad**: herramientas y armas se gastan al romper bloques y al pegar, la
  armadura al recibir golpes, el escudo al parar y el arco al disparar; al romperse
  suena `entity.item.break` y sale el evento de rotura. Lo que se gasta apila de 1.
- **Experiencia**: fórmula de niveles de vanilla, orbes que se reparten como
  `ExperienceOrb.award`, van hacia el jugador, se recogen cada 2 tics y suenan; las
  menas dan su intervalo (carbón 0–2, diamante y esmeralda 3–7, lapislázuli y cuarzo
  2–5, redstone 1–5, oro del Nether 0–1); las criaturas 5 (monstruos) o 1–3 (animales)
  si las mató un jugador; criar da 1–7.
- **Efectos y pociones**: los 40 efectos y las 46 pociones de 26.3 por id de registro;
  la regla de `MobEffectInstance.update`; Regeneración (50 >> nivel), Veneno
  (25 >> nivel, nunca mata), Wither, Hambre, Absorción, Fuerza/Debilidad al pegar,
  Resistencia, Resistencia al fuego y Respiración acuática; curación y daño
  instantáneos. Beber pociones (32 tics, devuelve el frasco), leche (limpia efectos),
  manzanas de oro, carne podrida, ojo de araña, pollo crudo, pez globo y patata venenosa.
- **Criaturas**: zombi (arde al sol, armadura 2), esqueleto (flechas cada 40 tics, 20
  en difícil, con la puntería y el daño por dificultad de vanilla; arde al sol), araña
  (neutral de día), creeper (se hincha a 3 bloques, se calma a 7, explota con radio 3
  rompiendo bloques con su botín y dañando por exposición), enderman (se enfada si lo
  miras a la cabeza o lo golpeas, esquiva los proyectiles teletransportándose). IA de
  objetivos: perseguir al jugador vulnerable más cercano, golpear al alcance cada 20
  tics, huir con pánico (pasivas golpeadas), ir hacia la pareja, pasear. Cuerpo con
  gravedad, rozamiento, choques y salto de un bloque; flota en el agua.
- **Aparición**: monstruos en la oscuridad con `isDarkEnoughToSpawn` (sorteo del cielo
  sobre 32, luz de bloques 0, brillo con el cielo oscurecido ≤ 0..7), pesos del
  Overworld, tope de 35 por jugador (70 en total) y a más de 24 bloques; se van a
  más de 96 bloques, al azar (1/800) a más de 32, y todos en pacífico.
- **Pasivas**: vida, daño, pánico, cría con su comida (`#<tipo>_food`), crías que
  tardan 20 minutos en crecer (o un 10 % menos por comida), gallinas que ponen huevos.
- **Botín de criaturas**: las tablas `minecraft:entities/*` de vanilla; carne cocinada
  si ardía, lo raro solo con `killed_by_player`, Saqueo ya entendido por el motor
  (falta que las armas lleven encantamientos), lana blanca de la oveja.
- **Proyectiles**: arco cargado (`getPowerForTime`, flecha crítica a plena carga,
  daño `ceil(velocidad · 2)`), flechas que se clavan y se recogen, bola de nieve
  (empuja sin daño), huevo (1/8 pollito, 1/32 de esos cuatro), perla de ender
  (teletransporte y 5 de daño, enfriamiento de 1 s).
- **Sonidos y partículas**: los de golpe del jugador, herida y muerte (los pone el
  cliente con `DamageEvent` y el evento 3), romper (evento 2001 a los demás), colocar
  (sonido del material a los demás), ruido de las criaturas, escudo, beber, flechas,
  orbes, subir de nivel, explosión, corazones de amor y humo al desaparecer.

## Mejoras y diferencias con vanilla

- El empuje con la dirección nula elige una dirección fija diminuta en vez de una
  al azar (mismo efecto, determinista).
- El camino es una búsqueda corta de cuatro direcciones, no el A* de vanilla.
  Suben un bloque; las pasivas no bajan más de uno y los monstruos hasta tres.
  Si el paso recto cabe, van en línea. El daño de caída y el ahogo usan las mismas
  cifras que el jugador.
- La IA del esqueleto se acerca a 12 bloques y se aleja a menos de 5 en vez de
  `RangedBowAttackGoal` con su ventaja de visión.
- El oscurecimiento del cielo usa la curva clásica; 26.3 lo saca de la línea de
  tiempo de atributos del entorno.
- La lava, el fuego y el ahogo siguen el camino de daño anterior (sin armadura), pero
  respetan Resistencia al fuego y Respiración acuática.

## Pendiente

- Guardar la experiencia, los efectos y el desgaste en `players.txt` (hoy se pierden
  al salir; el formato es de la ronda de guardado).
- Encantamientos en las armas (Saqueo, Filo, Protección): el motor de botín y las
  fórmulas ya los admiten.
- Ballesta, tridente, pociones arrojadizas y persistentes, y el `Explode` del TNT.
- `damage_source_properties` en `mc-loot` (discos de música del creeper, ranas).
- Colores de oveja y esquilar.

## Cómo se prueba

```bash
cargo test --workspace
cargo test -p mc-network combat     # fórmulas, paquetes, sesión y mundo
cargo test -p mc-loot --test entity_tables
cargo test -p mc-server entity_loot
```
