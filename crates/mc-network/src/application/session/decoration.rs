/// Avisa una sola vez si el data pack no trae la decoración: el mundo sigue sin ella.
static DECORATION_WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Los chunks a `radius` (Chebyshev) o menos de alguno de `chunks`, sin repetir.
fn chunk_ring(chunks: &[(i32, i32)], radius: i32) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = chunks
        .iter()
        .flat_map(|&(chunk_x, chunk_z)| {
            (-radius..=radius).flat_map(move |dx| (-radius..=radius).map(move |dz| (chunk_x + dx, chunk_z + dz)))
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

impl<'a, T, P, E, R, B, D, S> Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{
    /// Deja `chunks` listos para mandarse, como el estado `FULL` de vanilla: el terreno a
    /// dos chunks generado y la decoración a uno hecha (la de un vecino puede escribir en
    /// el chunk, y la luz mira `LIGHT_PAD` bloques del vecino).
    fn prepare_full_chunks(&mut self, chunks: &[(i32, i32)]) -> Result<(), SessionError> {
        self.generate_chunks(&chunk_ring(chunks, 2))?;
        let decorator = match crate::domain::world_state::decorator_for(&self.data_root, self.seed, self.dimension) {
            Ok(decorator) => decorator,
            Err(error) => {
                if !DECORATION_WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    eprintln!("[mundo] sin decoración ({error}): el terreno va sin árboles ni menas");
                }
                return Ok(());
            }
        };
        let ring = chunk_ring(chunks, 1);
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .decorate_chunks(&decorator, &ring);
        Ok(())
    }
}
