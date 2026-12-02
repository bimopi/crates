//! Reglas del mundo que vienen de `server.properties`: el borde, la protección del
//! spawn y la distancia de simulación.

use super::BlockCoord;

/// Tamaño por defecto del borde: `5.999997E7F` de `WorldBorder.Settings.DEFAULT`,
/// que como `float` es 59 999 968 bloques de lado.
pub const DEFAULT_BORDER_SIZE: f64 = 59_999_968.0;
/// `max-world-size` de vanilla: el borde nunca pasa de ±29 999 984.
pub const DEFAULT_ABSOLUTE_MAX_SIZE: i32 = 29_999_984;
/// Radio de `spawn-protection` por defecto.
pub const DEFAULT_SPAWN_PROTECTION: i32 = 16;
/// `simulation-distance` por defecto.
pub const DEFAULT_SIMULATION_DISTANCE: i32 = 10;

/// El borde del mundo (`net.minecraft.world.level.border.WorldBorder`), quieto: sin
/// cambio de tamaño en curso.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldBorder {
    pub center_x: f64,
    pub center_z: f64,
    pub size: f64,
    /// Límite absoluto de los lados (`max-world-size`).
    pub absolute_max_size: i32,
    /// Distancia a la que el cliente tiñe la pantalla de rojo.
    pub warning_blocks: i32,
    /// Segundos de aviso de un borde que se encoge.
    pub warning_time: i32,
}

impl Default for WorldBorder {
    fn default() -> Self {
        Self {
            center_x: 0.0,
            center_z: 0.0,
            size: DEFAULT_BORDER_SIZE,
            absolute_max_size: DEFAULT_ABSOLUTE_MAX_SIZE,
            warning_blocks: 5,
            // `WorldBorder.Settings.DEFAULT` trae 300 s (el campo suelto empieza en 15,
            // pero el borde del nivel siempre se crea desde los ajustes).
            warning_time: 300,
        }
    }
}

impl WorldBorder {
    /// El borde de vanilla con otro `max-world-size`.
    pub fn with_max_world_size(max_world_size: i32) -> Self {
        Self {
            absolute_max_size: max_world_size.clamp(1, DEFAULT_ABSOLUTE_MAX_SIZE),
            ..Self::default()
        }
    }

    fn clamp(&self, value: f64) -> f64 {
        let limit = f64::from(self.absolute_max_size);
        value.clamp(-limit, limit)
    }

    /// `getMinX`: el centro menos medio lado, sin salir del límite absoluto.
    pub fn min_x(&self) -> f64 {
        self.clamp(self.center_x - self.size / 2.0)
    }
    pub fn max_x(&self) -> f64 {
        self.clamp(self.center_x + self.size / 2.0)
    }
    pub fn min_z(&self) -> f64 {
        self.clamp(self.center_z - self.size / 2.0)
    }
    pub fn max_z(&self) -> f64 {
        self.clamp(self.center_z + self.size / 2.0)
    }

    /// `isWithinBounds(x, z)`: el mínimo dentro, el máximo fuera.
    pub fn contains(&self, x: f64, z: f64) -> bool {
        x >= self.min_x() && x < self.max_x() && z >= self.min_z() && z < self.max_z()
    }

    /// `isWithinBounds(BlockPos)`: la esquina del bloque.
    pub fn contains_block(&self, position: BlockCoord) -> bool {
        self.contains(f64::from(position.x), f64::from(position.z))
    }

    /// `isWithinBounds(AABB)` del cuerpo de un jugador (0,6 de ancho) con los pies en
    /// `(x, z)`: las dos esquinas, con el mismo margen de 1e-5 que vanilla.
    pub fn contains_body(&self, x: f64, z: f64) -> bool {
        const HALF_WIDTH: f64 = 0.3;
        const EPSILON: f64 = 1.0E-5_f32 as f64;
        self.contains(x - HALF_WIDTH, z - HALF_WIDTH)
            && self.contains(x + HALF_WIDTH - EPSILON, z + HALF_WIDTH - EPSILON)
    }
}

/// Las reglas del mundo que comparte cada sesión.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldRules {
    pub border: WorldBorder,
    /// Radio de la protección del spawn (`spawn-protection`). Cero la desactiva.
    pub spawn_protection: i32,
    /// Columna del spawn del mundo (el origen, como `/spawn`).
    pub spawn: (i32, i32),
    /// Distancia de simulación en chunks.
    pub simulation_distance: i32,
    /// Tope de `view-distance`. El cliente no puede pedir más que esto.
    pub view_distance: i32,
}

impl Default for WorldRules {
    fn default() -> Self {
        Self {
            border: WorldBorder::default(),
            spawn_protection: DEFAULT_SPAWN_PROTECTION,
            spawn: (0, 0),
            simulation_distance: DEFAULT_SIMULATION_DISTANCE,
            view_distance: crate::domain::flat_world::MAX_VIEW_DISTANCE,
        }
    }
}

impl WorldRules {
    /// `MinecraftServer.isUnderSpawnProtection`: el cuadrado de `radio` alrededor del
    /// spawn (distancia de Chebyshev), salvo para un operador.
    ///
    /// Diferencia con vanilla: vanilla desactiva la protección mientras la lista de
    /// operadores esté vacía. Aquí todavía no hay operadores, así que el creativo hace
    /// de operador (puede construir) y la supervivencia queda protegida.
    // TODO: usar la lista de operadores cuando exista (fase 7 del ROADMAP).
    pub fn under_spawn_protection(&self, position: BlockCoord, operator: bool) -> bool {
        if operator || self.spawn_protection <= 0 {
            return false;
        }
        let dx = (position.x - self.spawn.0).abs();
        let dz = (position.z - self.spawn.1).abs();
        dx.max(dz) <= self.spawn_protection
    }

    /// `ServerLevel.mayInteract`: ni dentro de la protección del spawn ni fuera del borde.
    pub fn may_interact(&self, position: BlockCoord, operator: bool) -> bool {
        !self.under_spawn_protection(position, operator) && self.border.contains_block(position)
    }

    /// ¿Se simula el chunk? Está a la distancia de simulación (Chebyshev, como el
    /// cuadrado de chunks de vanilla) de algún jugador.
    pub fn simulates_chunk(&self, chunk: (i32, i32), players: &[(i32, i32)]) -> bool {
        players.iter().any(|player| {
            (chunk.0 - player.0).abs().max((chunk.1 - player.1).abs()) <= self.simulation_distance
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_borde_por_defecto_es_el_de_vanilla() {
        let border = WorldBorder::default();
        assert_eq!(border.min_x(), -29_999_984.0);
        assert_eq!(border.max_z(), 29_999_984.0);
        assert!(border.contains(29_999_983.5, 0.0));
        assert!(!border.contains(29_999_984.0, 0.0), "el máximo queda fuera");
        assert!(border.contains_block(BlockCoord::new(-29_999_984, 64, 0)));
        assert_eq!(DEFAULT_BORDER_SIZE, f64::from(5.999_997E7_f32));
    }

    #[test]
    fn max_world_size_acota_el_borde() {
        let border = WorldBorder::with_max_world_size(1000);
        assert_eq!(border.max_x(), 1000.0);
        assert!(border.contains(999.0, -1000.0));
        assert!(!border.contains(1000.0, 0.0));
        assert!(border.contains_body(999.5, 0.0));
        assert!(!border.contains_body(999.8, 0.0), "el cuerpo asoma fuera");
    }

    #[test]
    fn la_proteccion_del_spawn_es_un_cuadrado_y_no_afecta_a_operadores() {
        let rules = WorldRules::default();
        assert!(rules.under_spawn_protection(BlockCoord::new(16, 70, -16), false));
        assert!(!rules.under_spawn_protection(BlockCoord::new(17, 70, 0), false));
        assert!(!rules.under_spawn_protection(BlockCoord::new(0, 70, 0), true));
        let off = WorldRules {
            spawn_protection: 0,
            ..WorldRules::default()
        };
        assert!(!off.under_spawn_protection(BlockCoord::new(0, 70, 0), false));
        assert!(!rules.may_interact(BlockCoord::new(3, 70, 3), false));
        let small = WorldRules {
            border: WorldBorder::with_max_world_size(100),
            ..WorldRules::default()
        };
        assert!(
            !small.may_interact(BlockCoord::new(200, 70, 0), true),
            "fuera del borde"
        );
    }

    #[test]
    fn la_simulacion_cubre_un_cuadrado_de_chunks() {
        let rules = WorldRules {
            simulation_distance: 4,
            ..WorldRules::default()
        };
        assert!(rules.simulates_chunk((4, -4), &[(0, 0)]));
        assert!(!rules.simulates_chunk((5, 0), &[(0, 0)]));
        assert!(rules.simulates_chunk((5, 0), &[(0, 0), (9, 0)]));
        assert!(!rules.simulates_chunk((0, 0), &[]));
    }
}
