//! Progreso de un jugador: criterios cumplidos de cada logro, libro de recetas y
//! estadísticas, con su formato de texto para guardarlo.

use std::collections::{BTreeMap, BTreeSet};

use super::stats::{StatType, Stats};

/// Libro de recetas (`ServerRecipeBook`): recetas conocidas, las nuevas sin ver y
/// los ajustes de las cuatro pestañas (abierto, filtrar lo fabricable).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecipeBook {
    pub known: BTreeSet<String>,
    pub highlight: BTreeSet<String>,
    /// Fabricación, horno, alto horno y ahumador.
    pub settings: [(bool, bool); 4],
}

impl RecipeBook {
    /// Añade recetas; devuelve las que eran nuevas.
    pub fn add(&mut self, recipes: &[String]) -> Vec<String> {
        let mut added = Vec::new();
        for recipe in recipes {
            if self.known.insert(recipe.clone()) {
                self.highlight.insert(recipe.clone());
                added.push(recipe.clone());
            }
        }
        added
    }

    pub fn contains(&self, recipe: &str) -> bool {
        self.known.contains(recipe)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayerProgress {
    /// Logro → criterio → cuándo se cumplió (milisegundos desde 1970).
    pub criteria: BTreeMap<String, BTreeMap<String, i64>>,
    pub recipes: RecipeBook,
    pub stats: Stats,
}

impl PlayerProgress {
    pub fn done_criteria(&self, advancement: &str) -> Vec<String> {
        self.criteria
            .get(advancement)
            .map(|done| done.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn criterion_done(&self, advancement: &str, criterion: &str) -> bool {
        self.criteria
            .get(advancement)
            .is_some_and(|done| done.contains_key(criterion))
    }

    pub fn complete_criterion(&mut self, advancement: &str, criterion: &str, now: i64) -> bool {
        self.criteria
            .entry(advancement.to_owned())
            .or_default()
            .insert(criterion.to_owned(), now)
            .is_none()
    }

    /// Texto para el archivo de progreso. Una línea por dato; las que no se
    /// entienden al leer se ignoran.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for (advancement, done) in &self.criteria {
            let fields: Vec<String> = done.iter().map(|(name, at)| format!("{name}={at}")).collect();
            text.push_str(&format!("adv {advancement} {}\n", fields.join(",")));
        }
        for recipe in &self.recipes.known {
            text.push_str(&format!("recipe {recipe}\n"));
        }
        for recipe in &self.recipes.highlight {
            text.push_str(&format!("highlight {recipe}\n"));
        }
        for (index, (open, filter)) in self.recipes.settings.iter().enumerate() {
            if *open || *filter {
                text.push_str(&format!("book {index} {} {}\n", u8::from(*open), u8::from(*filter)));
            }
        }
        for ((kind, id), value) in self.stats.all() {
            text.push_str(&format!("stat {} {id} {value}\n", kind.name()));
        }
        text
    }

    pub fn from_text(text: &str) -> Self {
        let mut progress = Self::default();
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            match parts.next() {
                Some("adv") => {
                    let (Some(advancement), fields) = (parts.next(), parts.next().unwrap_or("")) else {
                        continue;
                    };
                    for field in fields.split(',').filter(|field| !field.is_empty()) {
                        if let Some((name, at)) = field.split_once('=') {
                            if let Ok(at) = at.parse() {
                                progress.complete_criterion(advancement, name, at);
                            }
                        }
                    }
                }
                Some("recipe") => {
                    if let Some(recipe) = parts.next() {
                        progress.recipes.known.insert(recipe.to_owned());
                    }
                }
                Some("highlight") => {
                    if let Some(recipe) = parts.next() {
                        progress.recipes.highlight.insert(recipe.to_owned());
                    }
                }
                Some("book") => {
                    let numbers: Vec<usize> = parts.filter_map(|part| part.parse().ok()).collect();
                    if let [index, open, filter] = numbers[..] {
                        if index < 4 {
                            progress.recipes.settings[index] = (open == 1, filter == 1);
                        }
                    }
                }
                Some("stat") => {
                    let (Some(kind), Some(id), Some(value)) = (parts.next(), parts.next(), parts.next()) else {
                        continue;
                    };
                    if let (Some(kind), Ok(id), Ok(value)) = (StatType::from_name(kind), id.parse(), value.parse()) {
                        progress.stats.set((kind, id), value);
                    }
                }
                _ => {}
            }
        }
        // Lo leído del disco no está pendiente de enviar.
        progress.stats.take_dirty();
        progress
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_round_trips_through_text() {
        let mut progress = PlayerProgress::default();
        progress.complete_criterion("minecraft:story/root", "crafting_table", 1_700_000_000_000);
        progress.recipes.add(&["minecraft:oak_planks".to_owned()]);
        progress.recipes.highlight.clear();
        progress.recipes.settings[1] = (true, false);
        progress.stats.add_custom("jump", 12);
        progress.stats.add((StatType::Mined, 1), 3);
        progress.stats.take_dirty();
        let text = progress.to_text();
        assert_eq!(PlayerProgress::from_text(&text), progress);
        assert!(PlayerProgress::from_text("basura\nstat x y z\n").stats.is_empty());
    }
}
