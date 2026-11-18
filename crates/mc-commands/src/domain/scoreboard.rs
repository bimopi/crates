//! Marcadores y equipos (`net.minecraft.world.scores`): objetivos, puntuaciones,
//! huecos de visualización y equipos. Cada cambio devuelve lo que hay que anunciar a
//! los clientes (`ScoreboardChange`), así la red no tiene que comparar estados.

use std::collections::BTreeMap;

use super::text::{Text, NAMED_COLORS};

/// Criterios que existen sin datos de estadísticas (`ObjectiveCriteria`).
pub const SIMPLE_CRITERIA: [&str; 10] = [
    "dummy",
    "trigger",
    "deathCount",
    "playerKillCount",
    "totalKillCount",
    "health",
    "food",
    "air",
    "armor",
    "xp",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderType {
    Integer,
    Hearts,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Objective {
    pub name: String,
    pub criteria: String,
    pub display_name: Text,
    pub render_type: RenderType,
}

/// `Team.Visibility` y `Team.CollisionRule` comparten forma: nombre e id de red.
pub const VISIBILITY_NAMES: [&str; 4] = ["always", "never", "hideForOtherTeams", "hideForOwnTeam"];
pub const COLLISION_NAMES: [&str; 4] = ["always", "never", "pushOtherTeams", "pushOwnTeam"];

#[derive(Debug, Clone, PartialEq)]
pub struct Team {
    pub name: String,
    pub display_name: Text,
    pub prefix: Text,
    pub suffix: Text,
    /// Índice en `NAMED_COLORS`; `None` es `reset`.
    pub color: Option<u8>,
    pub friendly_fire: bool,
    pub see_friendly_invisibles: bool,
    pub name_tag_visibility: u8,
    pub death_message_visibility: u8,
    pub collision_rule: u8,
    pub members: Vec<String>,
}

impl Team {
    fn new(name: &str, display_name: Text) -> Self {
        Self {
            name: name.to_owned(),
            display_name,
            prefix: Text::empty(),
            suffix: Text::empty(),
            color: None,
            friendly_fire: true,
            see_friendly_invisibles: true,
            name_tag_visibility: 0,
            death_message_visibility: 0,
            collision_rule: 0,
            members: Vec::new(),
        }
    }

    /// Bits de `PlayerTeam.packOptions`.
    pub fn options(&self) -> u8 {
        u8::from(self.friendly_fire) | (u8::from(self.see_friendly_invisibles) << 1)
    }

    /// Nombre del equipo con su color, como lo muestra `/team list`.
    pub fn formatted_name(&self) -> Text {
        let mut text = Text::literal("[").append(self.display_name.clone()).append(Text::literal("]"));
        if let Some(color) = self.color {
            text = text.color(NAMED_COLORS[usize::from(color)]);
        }
        text.on_hover(Text::literal(self.name.clone()))
    }
}

/// Lo que cambió, para mandarlo a los clientes.
#[derive(Debug, Clone, PartialEq)]
pub enum ScoreboardChange {
    ObjectiveAdded(Objective),
    ObjectiveUpdated(Objective),
    ObjectiveRemoved(String),
    Display { slot: u8, objective: String },
    Score { holder: String, objective: String, value: i32 },
    ScoreReset { holder: String, objective: Option<String> },
    TeamAdded(Team),
    TeamUpdated(Team),
    TeamRemoved(String),
    TeamJoined { team: String, members: Vec<String> },
    TeamLeft { team: String, members: Vec<String> },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scoreboard {
    objectives: BTreeMap<String, Objective>,
    /// holder → objetivo → valor.
    scores: BTreeMap<String, BTreeMap<String, i32>>,
    /// hueco → objetivo.
    display: BTreeMap<u8, String>,
    teams: BTreeMap<String, Team>,
}

/// Id de un hueco por su nombre (`DisplaySlot`).
pub fn display_slot(name: &str) -> Option<u8> {
    match name {
        "list" => Some(0),
        "sidebar" => Some(1),
        "below_name" => Some(2),
        _ => {
            let color = name.strip_prefix("sidebar.team.")?;
            NAMED_COLORS
                .iter()
                .position(|candidate| *candidate == color)
                .map(|index| index as u8 + 3)
        }
    }
}

pub fn color_index(name: &str) -> Option<u8> {
    NAMED_COLORS
        .iter()
        .position(|candidate| *candidate == name)
        .map(|index| index as u8)
}

impl Scoreboard {
    pub fn objective(&self, name: &str) -> Option<&Objective> {
        self.objectives.get(name)
    }

    pub fn objectives(&self) -> impl Iterator<Item = &Objective> {
        self.objectives.values()
    }

    pub fn add_objective(&mut self, name: &str, criteria: &str, display_name: Option<Text>) -> Option<ScoreboardChange> {
        if self.objectives.contains_key(name) {
            return None;
        }
        let render_type = if criteria == "health" {
            RenderType::Hearts
        } else {
            RenderType::Integer
        };
        let objective = Objective {
            name: name.to_owned(),
            criteria: criteria.to_owned(),
            display_name: display_name.unwrap_or_else(|| Text::literal(name)),
            render_type,
        };
        self.objectives.insert(name.to_owned(), objective.clone());
        Some(ScoreboardChange::ObjectiveAdded(objective))
    }

    pub fn remove_objective(&mut self, name: &str) -> Vec<ScoreboardChange> {
        if self.objectives.remove(name).is_none() {
            return Vec::new();
        }
        for scores in self.scores.values_mut() {
            scores.remove(name);
        }
        self.scores.retain(|_, scores| !scores.is_empty());
        self.display.retain(|_, objective| objective != name);
        vec![ScoreboardChange::ObjectiveRemoved(name.to_owned())]
    }

    pub fn modify_objective(
        &mut self,
        name: &str,
        display_name: Option<Text>,
        render_type: Option<RenderType>,
    ) -> Option<ScoreboardChange> {
        let objective = self.objectives.get_mut(name)?;
        if let Some(display_name) = display_name {
            objective.display_name = display_name;
        }
        if let Some(render_type) = render_type {
            objective.render_type = render_type;
        }
        Some(ScoreboardChange::ObjectiveUpdated(objective.clone()))
    }

    pub fn set_display(&mut self, slot: u8, objective: Option<&str>) -> Option<ScoreboardChange> {
        match objective {
            Some(name) => {
                if !self.objectives.contains_key(name) || self.display.get(&slot).map(String::as_str) == Some(name) {
                    return None;
                }
                self.display.insert(slot, name.to_owned());
                Some(ScoreboardChange::Display {
                    slot,
                    objective: name.to_owned(),
                })
            }
            None => {
                self.display.remove(&slot)?;
                Some(ScoreboardChange::Display {
                    slot,
                    objective: String::new(),
                })
            }
        }
    }

    pub fn display(&self) -> impl Iterator<Item = (u8, &String)> {
        self.display.iter().map(|(slot, name)| (*slot, name))
    }

    pub fn score(&self, holder: &str, objective: &str) -> Option<i32> {
        self.scores.get(holder)?.get(objective).copied()
    }

    pub fn set_score(&mut self, holder: &str, objective: &str, value: i32) -> Option<ScoreboardChange> {
        if !self.objectives.contains_key(objective) {
            return None;
        }
        self.scores
            .entry(holder.to_owned())
            .or_default()
            .insert(objective.to_owned(), value);
        Some(ScoreboardChange::Score {
            holder: holder.to_owned(),
            objective: objective.to_owned(),
            value,
        })
    }

    pub fn reset_score(&mut self, holder: &str, objective: Option<&str>) -> Option<ScoreboardChange> {
        match objective {
            Some(objective) => {
                let scores = self.scores.get_mut(holder)?;
                scores.remove(objective)?;
                if scores.is_empty() {
                    self.scores.remove(holder);
                }
            }
            None => {
                self.scores.remove(holder)?;
            }
        }
        Some(ScoreboardChange::ScoreReset {
            holder: holder.to_owned(),
            objective: objective.map(str::to_owned),
        })
    }

    /// Puntuaciones de un holder (para `/scoreboard players list <holder>`).
    pub fn scores_of(&self, holder: &str) -> Vec<(String, i32)> {
        self.scores
            .get(holder)
            .map(|scores| scores.iter().map(|(objective, value)| (objective.clone(), *value)).collect())
            .unwrap_or_default()
    }

    /// Todos los que tienen alguna puntuación.
    pub fn holders(&self) -> Vec<String> {
        self.scores.keys().cloned().collect()
    }

    /// Las puntuaciones de un objetivo, para mandarlas a quien entra.
    pub fn scores_for(&self, objective: &str) -> Vec<(String, i32)> {
        self.scores
            .iter()
            .filter_map(|(holder, scores)| scores.get(objective).map(|value| (holder.clone(), *value)))
            .collect()
    }

    pub fn team(&self, name: &str) -> Option<&Team> {
        self.teams.get(name)
    }

    pub fn teams(&self) -> impl Iterator<Item = &Team> {
        self.teams.values()
    }

    pub fn team_of(&self, member: &str) -> Option<&Team> {
        self.teams.values().find(|team| team.members.iter().any(|name| name == member))
    }

    pub fn add_team(&mut self, name: &str, display_name: Option<Text>) -> Option<ScoreboardChange> {
        if self.teams.contains_key(name) {
            return None;
        }
        let team = Team::new(name, display_name.unwrap_or_else(|| Text::literal(name)));
        self.teams.insert(name.to_owned(), team.clone());
        Some(ScoreboardChange::TeamAdded(team))
    }

    pub fn remove_team(&mut self, name: &str) -> Option<ScoreboardChange> {
        self.teams.remove(name)?;
        Some(ScoreboardChange::TeamRemoved(name.to_owned()))
    }

    /// Cambia un equipo con `edit` y devuelve el anuncio.
    pub fn modify_team(&mut self, name: &str, edit: impl FnOnce(&mut Team)) -> Option<ScoreboardChange> {
        let team = self.teams.get_mut(name)?;
        edit(team);
        Some(ScoreboardChange::TeamUpdated(team.clone()))
    }

    /// Mete a los miembros en el equipo (sacándolos del que tuvieran antes).
    pub fn join_team(&mut self, name: &str, members: &[String]) -> Vec<ScoreboardChange> {
        if !self.teams.contains_key(name) {
            return Vec::new();
        }
        let mut changes = self.leave_team(members);
        let team = self.teams.get_mut(name).expect("comprobado arriba");
        let mut joined = Vec::new();
        for member in members {
            if !team.members.contains(member) {
                team.members.push(member.clone());
                joined.push(member.clone());
            }
        }
        if !joined.is_empty() {
            changes.push(ScoreboardChange::TeamJoined {
                team: name.to_owned(),
                members: joined,
            });
        }
        changes
    }

    pub fn leave_team(&mut self, members: &[String]) -> Vec<ScoreboardChange> {
        let mut changes = Vec::new();
        for team in self.teams.values_mut() {
            let left: Vec<String> = team
                .members
                .iter()
                .filter(|member| members.contains(member))
                .cloned()
                .collect();
            if left.is_empty() {
                continue;
            }
            team.members.retain(|member| !members.contains(member));
            changes.push(ScoreboardChange::TeamLeft {
                team: team.name.clone(),
                members: left,
            });
        }
        changes
    }

    /// Todo lo que necesita saber quien entra (como `PlayerList.updateEntireScoreboard`).
    pub fn snapshot(&self) -> Vec<ScoreboardChange> {
        let mut changes: Vec<ScoreboardChange> = self
            .teams
            .values()
            .map(|team| ScoreboardChange::TeamAdded(team.clone()))
            .collect();
        for objective in self.objectives.values() {
            changes.push(ScoreboardChange::ObjectiveAdded(objective.clone()));
            for (holder, value) in self.scores_for(&objective.name) {
                changes.push(ScoreboardChange::Score {
                    holder,
                    objective: objective.name.clone(),
                    value,
                });
            }
        }
        for (slot, objective) in &self.display {
            changes.push(ScoreboardChange::Display {
                slot: *slot,
                objective: objective.clone(),
            });
        }
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objectives_scores_and_display_slots() {
        let mut board = Scoreboard::default();
        assert!(board.add_objective("kills", "dummy", None).is_some());
        assert!(board.add_objective("kills", "dummy", None).is_none());
        assert!(board.set_score("Steve", "kills", 3).is_some());
        assert!(board.set_score("Steve", "nada", 3).is_none());
        assert_eq!(board.score("Steve", "kills"), Some(3));
        assert_eq!(display_slot("sidebar.team.red"), Some(15));
        assert!(board.set_display(1, Some("kills")).is_some());
        assert!(board.set_display(1, Some("kills")).is_none());
        let removed = board.remove_objective("kills");
        assert_eq!(removed, vec![ScoreboardChange::ObjectiveRemoved("kills".into())]);
        assert_eq!(board.score("Steve", "kills"), None);
        assert_eq!(board.display().count(), 0);
    }

    #[test]
    fn joining_a_team_leaves_the_previous_one() {
        let mut board = Scoreboard::default();
        board.add_team("rojo", None);
        board.add_team("azul", None);
        board.join_team("rojo", &["Steve".to_owned()]);
        let changes = board.join_team("azul", &["Steve".to_owned()]);
        assert_eq!(
            changes,
            vec![
                ScoreboardChange::TeamLeft { team: "rojo".into(), members: vec!["Steve".into()] },
                ScoreboardChange::TeamJoined { team: "azul".into(), members: vec!["Steve".into()] },
            ]
        );
        assert_eq!(board.team_of("Steve").map(|team| team.name.as_str()), Some("azul"));
        assert_eq!(board.team("azul").unwrap().options(), 3);
    }
}
