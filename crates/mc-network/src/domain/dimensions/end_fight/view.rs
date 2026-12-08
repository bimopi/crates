// Lo que un jugador que entra tiene que volver a ver de la pelea.

impl EndFight {
    /// Barra del dragón vivo: id de entidad y vida de 0 a 1.
    pub fn boss_bar(&self) -> Option<(i32, f32)> {
        self.dragon
            .map(|dragon| (dragon.id, dragon.health / DRAGON_HEALTH))
    }

    /// Fase y nubes que hay que repetir al entrar, cuando el cuerpo ya existe.
    pub fn living_data(&self) -> Vec<EndData> {
        let mut data = Vec::new();
        if let Some(dragon) = self.dragon {
            data.push(EndData {
                entity_id: dragon.id,
                datum: EndDatum::Phase(i32::from(self.phase)),
            });
        }
        for cloud in &self.clouds {
            data.push(EndData {
                entity_id: cloud.id,
                datum: EndDatum::Cloud {
                    radius: cloud.radius,
                    breath: true,
                },
            });
        }
        for crystal in &self.crystals {
            data.push(EndData {
                entity_id: crystal.id,
                datum: EndDatum::Crystal {
                    show_bottom: crystal.show_bottom,
                    beam: crystal.beam,
                },
            });
        }
        data
    }

    /// Cristal cuyo cuerpo de 2×2 contiene el punto. Las flechas lo usan.
    pub fn crystal_at(&self, x: f64, y: f64, z: f64) -> Option<i32> {
        self.crystals.iter().find_map(|crystal| {
            let flat = (x - crystal.x).abs() <= 1.2 && (z - crystal.z).abs() <= 1.2;
            (flat && y >= crystal.y - 0.3 && y <= crystal.y + 2.3).then_some(crystal.id)
        })
    }

    /// Parte del dragón vivo cuya caja real contiene el punto (para flechas y proyectiles).
    pub fn dragon_at(&self, x: f64, y: f64, z: f64) -> Option<i32> {
        let dragon = self.dragon?;
        if self.dying || dragon.health <= 0.0 {
            return None;
        }
        for (idx, part) in dragon.parts.iter().enumerate() {
            if part.contains(x, y, z) {
                return Some(dragon.id + 1 + idx as i32);
            }
        }
        None
    }
}
