// Distancia de simulación: qué chunks avanzan en el tic (fluidos y criaturas).
// Vanilla solo hace avanzar los chunks a `simulation-distance` de algún jugador; la
// distancia de vista solo decide qué chunks ve el cliente.

impl WorldState {
    /// Fija la zona simulada: los chunks a `distance` (cuadrado de Chebyshev) de algún
    /// jugador. Se llama en cada tic con las posiciones `(x, z)` de los jugadores.
    pub fn set_simulation_area(&mut self, players: &[(f64, f64)], distance: i32) {
        let chunks = players
            .iter()
            .map(|&(x, z)| (x.floor() as i32 >> 4, z.floor() as i32 >> 4))
            .collect();
        self.simulation = Some((chunks, distance.max(0)));
    }

    /// ¿Avanza en el tic el chunk de esta posición? Sin zona fijada, todo avanza.
    pub fn is_simulated(&self, position: BlockCoord) -> bool {
        let Some((players, distance)) = &self.simulation else {
            return true;
        };
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
        players
            .iter()
            .any(|player| (chunk.0 - player.0).abs().max((chunk.1 - player.1).abs()) <= *distance)
    }
}

#[cfg(test)]
mod simulation_tests {
    use super::*;

    #[test]
    fn un_fluido_lejano_espera_hasta_que_alguien_se_acerque() {
        let mut world = WorldState::flat();
        let far = BlockCoord::new(40, 64, 0);
        world.set_block_state(far, fluid::WATER);
        world.set_simulation_area(&[(0.0, 0.0)], 1);
        assert!(!world.is_simulated(far));
        assert!(world.step_fluids().is_empty(), "lejos no fluye");
        assert!(world.step_fluids().is_empty(), "y sigue esperando en la cola");
        world.set_simulation_area(&[(40.0, 0.0)], 1);
        assert!(!world.step_fluids().is_empty(), "con un jugador cerca, fluye");
    }
}
