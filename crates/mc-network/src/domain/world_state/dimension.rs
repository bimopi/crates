impl WorldState {
    /// Un mundo vacío de una dimensión.
    pub fn for_dimension(dimension: super::dimensions::Dimension) -> Self {
        Self {
            dimension,
            ..Self::default()
        }
    }

    /// La dimensión de este mundo.
    pub fn dimension(&self) -> super::dimensions::Dimension {
        self.dimension
    }

    /// Cambia la dimensión (al cargar un mundo guardado de otra dimensión).
    pub fn set_dimension(&mut self, dimension: super::dimensions::Dimension) {
        self.dimension = dimension;
        self.light_cache.clear();
    }

    /// Los bloques de un chunk recortados a las secciones que ve el cliente.
    fn client_states(&self, states: Vec<i32>) -> Vec<i32> {
        super::dimensions::window::clip_states(self.dimension, states)
    }

    /// La luz de un chunk recortada a las secciones que ve el cliente.
    fn client_light(&self, light: ChunkLight) -> ChunkLight {
        super::dimensions::window::clip_light(self.dimension, light)
    }

    /// Bloques de portal del Nether puestos en el mundo. El terreno generado no trae
    /// ninguno, así que basta con mirar los cambios (es el `PoiManager` de vanilla).
    pub fn nether_portals(&self) -> Vec<BlockCoord> {
        self.overrides
            .iter()
            .filter(|(_, state)| super::dimensions::nether_portal::is_portal(**state))
            .map(|(position, _)| *position)
            .collect()
    }

    /// Altura `MOTION_BLOCKING` de una columna con las ediciones: la `y` encima del
    /// bloque más alto que bloquea el movimiento (o tiene fluido).
    pub fn motion_blocking_height(&self, x: i32, z: i32) -> i32 {
        let top = MIN_Y + WORLD_HEIGHT as i32 - 1;
        let mut y = top;
        while y >= MIN_Y {
            if super::heightmap::is_motion_blocking(self.block_state(BlockCoord::new(x, y, z))) {
                return y + 1;
            }
            y -= 1;
        }
        MIN_Y
    }
}

#[cfg(test)]
mod dimension_tests {
    use super::*;
    use crate::domain::dimensions::Dimension;

    #[test]
    fn el_nether_manda_dieciséis_secciones() {
        let mut world = WorldState::flat();
        world.set_dimension(Dimension::Nether);
        let payload = world.chunk_payloads(&[(0, 0)]).remove(0);
        assert_eq!(payload.block_states.len(), 16 * 4096);
        assert_eq!(payload.light.block.len(), 18);
        assert!(payload.light.sky.iter().all(|section| section.iter().all(|&b| b == 0)));
        let overworld = WorldState::flat().chunk_payloads(&[(0, 0)]).remove(0);
        assert_eq!(overworld.block_states.len(), SECTION_COUNT * 4096);
    }

    #[test]
    fn los_portales_salen_de_los_cambios() {
        let mut world = WorldState::flat();
        let cell = BlockCoord::new(3, 70, 3);
        world.set_block_state(cell, crate::domain::dimensions::nether_portal::NETHER_PORTAL_X);
        assert_eq!(world.nether_portals(), vec![cell]);
        assert_eq!(world.motion_blocking_height(3, 3), 64);
    }
}
