// Fuente de salida, huevo y puertas hacia las islas exteriores.

impl EndFight {
    /// Destino conocido de una puerta: el guardado en su configuración, o para las
    /// puertas lejanas sin configuración, vuelta a la plataforma; para las de la isla
    /// central sin configuración, dirección hacia el anillo exterior (~1024 bloques).
    pub fn gateway_destination_with(&self, cell: BlockCoord) -> (f64, f64, f64, bool) {
        if let Some(cfg) = self.gateway_configs.get(&cell) {
            return (
                f64::from(cfg.exit.x) + 0.5,
                f64::from(cfg.exit.y),
                f64::from(cfg.exit.z) + 0.5,
                cfg.exact,
            );
        }
        Self::gateway_destination(cell)
    }

    /// Destino base de una puerta: lejos del centro se vuelve a la plataforma; cerca,
    /// se sale hacia el anillo de islas (unos 1024 bloques).
    pub fn gateway_destination(cell: BlockCoord) -> (f64, f64, f64, bool) {
        if cell.x.abs() > 320 || cell.z.abs() > 320 {
            (
                f64::from(END_SPAWN.x) + 0.5,
                f64::from(END_SPAWN.y),
                f64::from(END_SPAWN.z) + 0.5,
                true,
            )
        } else {
            let len = (f64::from(cell.x).powi(2) + f64::from(cell.z).powi(2)).sqrt();
            let (dx, dz) = if len > 1e-6 {
                (f64::from(cell.x) / len, f64::from(cell.z) / len)
            } else {
                (1.0, 0.0)
            };
            let x = dx * 1_024.0;
            let z = dz * 1_024.0;
            (x.floor() + 0.5, 75.0, z.floor() + 0.5, false)
        }
    }

    pub fn gateway_config(&self, cell: BlockCoord) -> Option<GatewayConfig> {
        self.gateway_configs.get(&cell).copied()
    }

    pub fn gateway_configs(&self) -> impl Iterator<Item = (BlockCoord, GatewayConfig)> + '_ {
        self.gateway_configs.iter().map(|(&pos, &cfg)| (pos, cfg))
    }

    pub fn set_gateway_config(&mut self, cell: BlockCoord, exit: BlockCoord, exact: bool) {
        self.gateway_configs
            .insert(cell, GatewayConfig { exit, exact });
        self.changed = true;
    }

    pub fn restore_gateway_config(&mut self, cell: BlockCoord, exit: BlockCoord, exact: bool) {
        self.gateway_configs
            .insert(cell, GatewayConfig { exit, exact });
    }

    pub fn trigger_gateway_cooldown(&mut self, cell: BlockCoord) -> bool {
        if self.gateway_cooldowns.contains_key(&cell) {
            return false;
        }
        self.gateway_cooldowns.insert(cell, 40);
        true
    }

    pub fn can_entity_use_gateway(&self, entity_id: i32) -> bool {
        !self.entity_gateway_cooldowns.contains_key(&entity_id)
    }

    pub fn set_entity_gateway_cooldown(&mut self, entity_id: i32, ticks: u32) {
        self.entity_gateway_cooldowns.insert(entity_id, ticks);
    }

    pub(super) fn tick_gateway_cooldowns(&mut self) {
        self.gateway_cooldowns.retain(|_, ticks| {
            *ticks = ticks.saturating_sub(1);
            *ticks > 0
        });
        self.entity_gateway_cooldowns.retain(|_, ticks| {
            *ticks = ticks.saturating_sub(1);
            *ticks > 0
        });
    }

    /// Cruce de una puerta (devuelve el destino guardado o estimado).
    pub fn use_gateway(&mut self, cell: BlockCoord) -> GatewayTrip {
        let (x, y, z, exact_y) = self.gateway_destination_with(cell);
        GatewayTrip {
            x,
            y,
            z,
            exact_y,
            blocks: Vec::new(),
        }
    }

    /// Activa la fuente, pone el huevo (solo la primera victoria) y la primera puerta,
    /// si la columna central de roca madre ya está y todavía no se había abierto.
    pub(super) fn open_exit(&mut self, get: &impl Fn(BlockCoord) -> i32, events: &mut EndEvents) {
        if self.exit_built || !self.dead {
            return;
        }
        let Some(base) = fountain_base(get) else {
            return;
        };
        let center = BlockCoord::new(0, base, 0);
        events.blocks.extend(end_portal::exit_fountain(center, true));
        if !self.previously_killed {
            events.blocks.push((
                center.offset((0, 4, 0)),
                block_state::default_state("dragon_egg"),
            ));
        }
        if self.gateways == 0 {
            events.blocks.extend(self.place_next_shell());
        }
        self.exit_built = true;
        self.changed = true;
    }

    pub(super) fn place_next_shell(&mut self) -> Vec<(BlockCoord, i32)> {
        if self.gateways >= 20 {
            return Vec::new();
        }
        let origin = rim_center(self.seed, self.gateways);
        self.gateways += 1;
        self.changed = true;
        gateway_shell(origin)
    }
}

/// Paquete con el que el cliente crea el dragón, un cristal o una bola de fuego.
pub fn spawn_packet(body: &EndBody) -> ClientboundPacket {
    ClientboundPacket::Combat(CombatPacket::Spawn {
        entity_id: body.entity_id,
        uuid: Uuid::from_u128(0xE000_0000_0000_0000 | u128::from(body.entity_id as u32)),
        entity_type: body.entity_type,
        position: (body.x, body.y, body.z),
        velocity: (body.vx, body.vy, body.vz),
        yaw: body.yaw,
        pitch: body.pitch,
        data: body.data,
    })
}

fn dragon_uuid(entity_id: i32) -> Uuid {
    Uuid::from_u128(0xE000_0000_0000_0000 | u128::from(entity_id as u32))
}

/// Barra rosa, con la música y el oscurecido de la pelea.
pub fn boss_packet(note: EndBoss) -> ClientboundPacket {
    let (entity_id, operation) = match note {
        EndBoss::Add { entity_id, progress } => (
            entity_id,
            BossEventOperation::Add {
                name: Text::key("entity.minecraft.ender_dragon"),
                progress,
                color: 0,
                overlay: 0,
                flags: 0x1 | 0x2,
            },
        ),
        EndBoss::Progress { entity_id, progress } => (entity_id, BossEventOperation::UpdateProgress(progress)),
        EndBoss::Remove { entity_id } => (entity_id, BossEventOperation::Remove),
    };
    ClientboundPacket::Server(ServerPacket::BossEvent {
        uuid: dragon_uuid(entity_id),
        operation,
    })
}

/// Fase del dragón o radio de la nube. La partícula de aliento solo va al crear la nube.
pub fn datum_packet(item: &EndData) -> ClientboundPacket {
    let values = match item.datum {
        EndDatum::Phase(phase) => vec![(16, DataValue::Int(phase))],
        EndDatum::Cloud { radius, breath } => {
            let mut values = vec![(8, DataValue::Float(radius))];
            if breath {
                values.push((10, DataValue::DragonBreath));
            }
            values
        }
        EndDatum::Crystal { show_bottom, beam } => {
            vec![(8, DataValue::OptPos(beam)), (9, DataValue::Bool(show_bottom))]
        }
    };
    ClientboundPacket::Combat(CombatPacket::EntityData {
        entity_id: item.entity_id,
        values,
    })
}

/// Orden barajado de los 20 gateways del anillo (`EnderDragonFight` con `LegacyRandom(seed)`).
pub fn rim_center(seed: i64, slot: u8) -> BlockCoord {
    let mut order: Vec<i32> = (0..20).collect();
    let mut random = super::end_islands::LegacyRandom::new(seed);
    for i in (2..=order.len()).rev() {
        let j = random.next_int_bounded(i as i32) as usize;
        order.swap(i - 1, j);
    }
    let index = order[19 - usize::from(slot.min(19))];
    let angle = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 20.0 * f64::from(index));
    BlockCoord::new(
        (angle.cos() * 96.0).floor() as i32,
        75,
        (angle.sin() * 96.0).floor() as i32,
    )
}

/// Bloques de una puerta del End (`EndGatewayFeature`).
pub fn gateway_shell(origin: BlockCoord) -> Vec<(BlockCoord, i32)> {
    let gateway = block_state::default_state("end_gateway");
    let mut blocks = Vec::new();
    for y in -2i32..=2 {
        for z in -1..=1 {
            for x in -1..=1 {
                let cap = y.abs() == 2;
                let state = if x == 0 && y == 0 && z == 0 {
                    gateway
                } else if y == 0 {
                    0
                } else if cap && x == 0 && z == 0 {
                    BEDROCK
                } else if (x == 0 || z == 0) && !cap {
                    BEDROCK
                } else {
                    0
                };
                blocks.push((origin.offset((x, y, z)), state));
            }
        }
    }
    blocks
}

/// Isla de aterrizaje de piedra del End (`EndIslandFeature` con `RandomSource.create(pos.asLong())`).
pub fn place_end_island_blocks(origin: BlockCoord) -> Vec<(BlockCoord, i32)> {
    let packed = ((i64::from(origin.x) & 0x3FF_FFFF) << 38)
        | ((i64::from(origin.z) & 0x3FF_FFFF) << 12)
        | (i64::from(origin.y) & 0xFFF);
    let mut random = super::end_islands::LegacyRandom::new(packed);
    let end_stone = block_state::default_state("end_stone");
    let mut blocks = Vec::new();
    let mut size = random.next_int_bounded(3) as f32 + 4.0;
    let mut y = 0;
    while size > 0.5 {
        let min = (-size).floor() as i32;
        let max = size.ceil() as i32;
        let limit = (size + 1.0) * (size + 1.0);
        for x in min..=max {
            for z in min..=max {
                if (x * x + z * z) as f32 <= limit {
                    blocks.push((origin.offset((x, y, z)), end_stone));
                }
            }
        }
        size -= random.next_int_bounded(2) as f32 + 0.5;
        y -= 1;
    }
    blocks
}

/// `TheEndGatewayBlockEntity.findTallestBlock` en el End (`y` de `255` a `0`).
pub fn tallest_block(
    get: &impl Fn(BlockCoord) -> i32,
    around: BlockCoord,
    dist: i32,
    allow_bedrock: bool,
) -> BlockCoord {
    let mut tallest: Option<BlockCoord> = None;
    for xd in -dist..=dist {
        for zd in -dist..=dist {
            if xd == 0 && zd == 0 && !allow_bedrock {
                continue;
            }
            let floor = tallest.map_or(0, |t| t.y);
            let mut y = 255;
            while y > floor {
                let cell = BlockCoord::new(around.x + xd, y, around.z + zd);
                let state = get(cell);
                if heightmap::is_motion_blocking(state) && (allow_bedrock || state != BEDROCK) {
                    tallest = Some(cell);
                    break;
                }
                y -= 1;
            }
        }
    }
    tallest.unwrap_or(around)
}

/// `TheEndGatewayBlockEntity.findExitPosition`: si `exact`, el bloque `exit`; si no,
/// uno encima del bloque más alto alrededor de `exit.above(2)` en radio 5 (sin bedrock).
pub fn find_exit_position(
    get: &impl Fn(BlockCoord) -> i32,
    exit: BlockCoord,
    exact: bool,
) -> (f64, f64, f64) {
    if exact {
        return (
            f64::from(exit.x) + 0.5,
            f64::from(exit.y),
            f64::from(exit.z) + 0.5,
        );
    }
    let top = tallest_block(get, exit.offset((0, 2, 0)), 5, false);
    (
        f64::from(top.x) + 0.5,
        f64::from(top.y + 1),
        f64::from(top.z) + 0.5,
    )
}

/// `TheEndGatewayBlockEntity.findValidSpawnInChunk`: piedra del End con dos huecos
/// libres encima más cercana al origen `(0, 0, 0)`.
pub fn find_valid_spawn_in_chunk(
    get: &impl Fn(BlockCoord) -> i32,
    chunk_x: i32,
    chunk_z: i32,
) -> Option<BlockCoord> {
    let mut closest: Option<(BlockCoord, f64)> = None;
    for z in chunk_z * 16..chunk_z * 16 + 16 {
        for y in 30..256 {
            for x in chunk_x * 16..chunk_x * 16 + 16 {
                let cell = BlockCoord::new(x, y, z);
                if !block_state::is(get(cell), "end_stone")
                    || heightmap::is_motion_blocking(get(cell.offset((0, 1, 0))))
                    || heightmap::is_motion_blocking(get(cell.offset((0, 2, 0))))
                {
                    continue;
                }
                let d = (f64::from(x) + 0.5).powi(2)
                    + (f64::from(y) + 0.5).powi(2)
                    + (f64::from(z) + 0.5).powi(2);
                if closest.is_none_or(|(_, best)| d < best) {
                    closest = Some((cell, d));
                }
            }
        }
    }
    closest.map(|(cell, _)| cell)
}
