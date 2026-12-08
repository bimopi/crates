// Reglas de juego y lo que piden los comandos del mundo (`/weather` con duración,
// `/kill` de una criatura). Otro `impl` de `WorldState`, como el resto del módulo.

impl WorldState {
    pub fn game_rules(&self) -> &mc_commands::domain::gamerules::GameRules {
        &self.game_rules
    }

    /// Cambia una regla. Falso si no existe o el valor no vale; un cambio real marca
    /// el mundo para guardarlo.
    pub fn set_game_rule(&mut self, id: &str, value: mc_commands::domain::gamerules::RuleValue) -> bool {
        let before = self.game_rules.get(id);
        if !self.game_rules.set(id, value) {
            return false;
        }
        if before != Some(value) {
            self.dirty = true;
        }
        true
    }

    /// Restaura las reglas guardadas sin marcar el mundo.
    pub fn restore_game_rules(&mut self, rules: mc_commands::domain::gamerules::GameRules) {
        self.game_rules = rules;
    }

    /// `/weather <tipo> <duración>`: el clima dura exactamente esos tics.
    pub fn set_weather_for(&mut self, weather: i32, ticks: i32) {
        self.set_weather(weather);
        self.weather_remaining = ticks.max(1);
    }

    /// Mueve una criatura (`/teleport`). Falso si no existe.
    pub fn teleport_mob(&mut self, entity_id: i32, x: f64, y: f64, z: f64, yaw: f32) -> bool {
        let Some(mob) = self.mobs.iter_mut().find(|mob| mob.entity_id == entity_id) else {
            return false;
        };
        mob.x = x;
        mob.y = y;
        mob.z = z;
        mob.yaw = yaw;
        true
    }

    /// Quita una criatura (`/kill`). Falso si no existe.
    pub fn remove_mob(&mut self, entity_id: i32) -> bool {
        let before = self.mobs.len();
        self.mobs.retain(|mob| mob.entity_id != entity_id);
        let removed = before != self.mobs.len();
        if removed {
            self.dirty = true;
        }
        removed
    }
}
