// Fuente de salida, huevo y puertas hacia las islas exteriores.

impl EndFight {
    /// Destino de una puerta: lejos del centro se vuelve a la plataforma; cerca,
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
            let angle = f64::from(cell.z).atan2(f64::from(cell.x));
            let x = angle.cos() * 1_024.0;
            let z = angle.sin() * 1_024.0;
            (x.floor() + 0.5, 0.0, z.floor() + 0.5, false)
        }
    }

    /// Cruce de una puerta. Si el dragón ya murió y la puerta es de la isla central,
    /// abre la siguiente del anillo (hasta veinte).
    pub fn use_gateway(&mut self, cell: BlockCoord) -> GatewayTrip {
        let (x, y, z, exact_y) = Self::gateway_destination(cell);
        let near = cell.x.abs() <= 320 && cell.z.abs() <= 320;
        let blocks = if self.dead && near {
            self.place_next_shell()
        } else {
            Vec::new()
        };
        GatewayTrip { x, y, z, exact_y, blocks }
    }

    /// Activa la fuente, pone el huevo y la primera puerta, si la columna central
    /// de roca madre ya está y todavía no se había abierto.
    pub(super) fn open_exit(&mut self, get: &impl Fn(BlockCoord) -> i32, events: &mut EndEvents) {
        if self.exit_built || !self.dead {
            return;
        }
        let Some(base) = fountain_base(get) else {
            return;
        };
        let center = BlockCoord::new(0, base, 0);
        events.blocks.extend(end_portal::exit_fountain(center, true));
        events.blocks.push((
            center.offset((0, 4, 0)),
            block_state::default_state("dragon_egg"),
        ));
        if self.gateways == 0 {
            events.blocks.extend(self.place_next_shell());
        }
        self.exit_built = true;
        self.changed = true;
    }

    fn place_next_shell(&mut self) -> Vec<(BlockCoord, i32)> {
        if self.gateways >= 20 {
            return Vec::new();
        }
        let origin = rim_center(self.gateways);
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
        data: 0,
    })
}

fn rim_center(index: u8) -> BlockCoord {
    let angle = std::f64::consts::TAU * f64::from(index) / 20.0;
    BlockCoord::new((angle.cos() * 96.0).floor() as i32, 75, (angle.sin() * 96.0).floor() as i32)
}

fn gateway_shell(origin: BlockCoord) -> Vec<(BlockCoord, i32)> {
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
