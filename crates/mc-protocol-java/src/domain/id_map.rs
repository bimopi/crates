/// Tabla de ids comprimida en tramos: `(desde, hacia, largo)` dice que los ids
/// `desde..desde+largo` van a `hacia..hacia+largo`. Un `hacia` negativo marca ids
/// que el otro lado no tiene. Así caben 35 723 estados de bloque en unos cientos de tramos.
#[derive(Debug)]
pub struct IdRuns {
    pub len: usize,
    pub runs: &'static [(i32, i32, i32)],
}

impl IdRuns {
    /// El id del otro lado, o `None` si no existe allí (o el id está fuera de la tabla).
    pub fn map(&self, id: i32) -> Option<i32> {
        if id < 0 || id as usize >= self.len {
            return None;
        }
        let index = match self.runs.binary_search_by(|run| run.0.cmp(&id)) {
            Ok(index) => index,
            Err(0) => return None,
            Err(index) => index - 1,
        };
        let (start, target, length) = self.runs[index];
        if target < 0 || id >= start + length {
            return None;
        }
        Some(target + (id - start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TABLE: IdRuns = IdRuns {
        len: 10,
        runs: &[(0, 0, 3), (3, -1, 2), (5, 10, 5)],
    };

    #[test]
    fn runs_map_each_id_and_mark_the_missing_ones() {
        assert_eq!(TABLE.map(0), Some(0));
        assert_eq!(TABLE.map(2), Some(2));
        assert_eq!(TABLE.map(3), None);
        assert_eq!(TABLE.map(4), None);
        assert_eq!(TABLE.map(5), Some(10));
        assert_eq!(TABLE.map(9), Some(14));
        assert_eq!(TABLE.map(10), None);
        assert_eq!(TABLE.map(-1), None);
    }
}
