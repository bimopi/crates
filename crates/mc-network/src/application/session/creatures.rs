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
    /// Anuncia a quien entra las criaturas que ya andan por el mundo.
    fn send_existing_mobs(&mut self) -> Result<(), SessionError> {
        let mobs = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mobs();
        for mob in mobs {
            self.send(&mobs::add_packet(&mob))?;
            self.send(&mobs::sync_packet(&mob))?;
        }
        Ok(())
    }
}
