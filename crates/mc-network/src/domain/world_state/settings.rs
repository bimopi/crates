impl WorldState {
    pub fn time(&self) -> i64 {
        self.time
    }

    /// Avanza el reloj del mundo `ticks` tics. No marca el mundo como cambiado: si lo
    /// hiciera, el archivo entero se reescribiría cada 2 s aunque nadie tocara nada. La
    /// hora se guarda con el siguiente cambio real y siempre al cerrar.
    pub fn advance_time(&mut self, ticks: i64) {
        self.time += ticks;
    }

    pub fn set_time(&mut self, ticks: i64) {
        if self.time != ticks {
            self.time = ticks;
            self.dirty = true;
        }
    }

    pub fn difficulty(&self) -> i32 {
        self.difficulty
    }

    pub fn set_difficulty(&mut self, level: i32) {
        let level = level.clamp(0, 3);
        if self.difficulty != level {
            self.difficulty = level;
            self.dirty = true;
        }
    }

    pub fn weather(&self) -> i32 {
        self.weather
    }

    pub fn weather_remaining(&self) -> i32 {
        self.weather_remaining
    }

    pub fn set_weather(&mut self, weather: i32) {
        let weather = weather.clamp(0, 2);
        self.weather_remaining = weather::duration(weather, self.time as u64);
        if self.weather != weather {
            self.weather = weather;
            self.dirty = true;
        }
    }

    /// Avanza un tic el temporizador del clima. Cuando se agota elige el siguiente
    /// clima de la ronda y devuelve `Some`, marcando el mundo como sucio.
    pub fn tick_weather(&mut self) -> Option<i32> {
        self.weather_remaining -= 1;
        if self.weather_remaining > 0 {
            return None;
        }
        let next = weather::next(self.weather, self.time as u64);
        self.weather = next;
        self.weather_remaining = weather::duration(next, self.time as u64);
        self.dirty = true;
        Some(next)
    }

    /// Aplica los ajustes leídos del archivo sin marcar el mundo como sucio.
    pub fn restore_settings(&mut self, time: i64, difficulty: i32, weather: i32) {
        self.time = time;
        self.difficulty = difficulty.clamp(0, 3);
        self.weather = weather.clamp(0, 2);
        self.weather_remaining = weather::duration(self.weather, time as u64);
    }
}
