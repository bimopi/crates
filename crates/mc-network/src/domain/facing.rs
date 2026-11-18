//! Las seis direcciones de vanilla (`Direction`), con el nombre que usan las
//! propiedades de estado (`facing`, `north`...).

use super::BlockCoord;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Facing {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Facing {
    /// Orden de `Direction.values()`: abajo, arriba, norte, sur, oeste, este.
    pub const ALL: [Facing; 6] = [
        Facing::Down,
        Facing::Up,
        Facing::North,
        Facing::South,
        Facing::West,
        Facing::East,
    ];
    /// Orden de `Direction.Plane.HORIZONTAL`: norte, este, sur, oeste.
    pub const HORIZONTAL: [Facing; 4] = [Facing::North, Facing::East, Facing::South, Facing::West];

    pub fn offset(self) -> (i32, i32, i32) {
        match self {
            Facing::Down => (0, -1, 0),
            Facing::Up => (0, 1, 0),
            Facing::North => (0, 0, -1),
            Facing::South => (0, 0, 1),
            Facing::West => (-1, 0, 0),
            Facing::East => (1, 0, 0),
        }
    }

    pub fn opposite(self) -> Facing {
        match self {
            Facing::Down => Facing::Up,
            Facing::Up => Facing::Down,
            Facing::North => Facing::South,
            Facing::South => Facing::North,
            Facing::West => Facing::East,
            Facing::East => Facing::West,
        }
    }

    /// Giro horario visto desde arriba (`getClockWise`). Las verticales no giran.
    pub fn clockwise(self) -> Facing {
        match self {
            Facing::North => Facing::East,
            Facing::East => Facing::South,
            Facing::South => Facing::West,
            Facing::West => Facing::North,
            other => other,
        }
    }

    pub fn counter_clockwise(self) -> Facing {
        self.clockwise().opposite()
    }

    pub fn is_horizontal(self) -> bool {
        !matches!(self, Facing::Down | Facing::Up)
    }

    pub fn name(self) -> &'static str {
        match self {
            Facing::Down => "down",
            Facing::Up => "up",
            Facing::North => "north",
            Facing::South => "south",
            Facing::West => "west",
            Facing::East => "east",
        }
    }

    pub fn from_name(name: &str) -> Option<Facing> {
        Facing::ALL.into_iter().find(|facing| facing.name() == name)
    }

    /// Casilla vecina de `position` en esta dirección.
    pub fn step(self, position: BlockCoord) -> BlockCoord {
        position.offset(self.offset())
    }

    /// Casilla a `distance` bloques en esta dirección.
    pub fn step_by(self, position: BlockCoord, distance: i32) -> BlockCoord {
        let (dx, dy, dz) = self.offset();
        position.offset((dx * distance, dy * distance, dz * distance))
    }
}

/// `facing` del estado, si lo tiene.
pub fn facing_of(state: i32) -> Option<Facing> {
    Facing::from_name(super::block_state::get(state, "facing")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_turn_and_reverse_like_vanilla() {
        for facing in Facing::ALL {
            assert_eq!(facing.opposite().opposite(), facing);
            assert_eq!(Facing::from_name(facing.name()), Some(facing));
        }
        assert_eq!(Facing::North.clockwise(), Facing::East);
        assert_eq!(Facing::North.counter_clockwise(), Facing::West);
        assert_eq!(Facing::Up.clockwise(), Facing::Up);
        let origin = BlockCoord::new(0, 0, 0);
        assert_eq!(Facing::East.step_by(origin, 3), BlockCoord::new(3, 0, 0));
    }
}
