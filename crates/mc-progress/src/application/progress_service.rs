//! El árbol de logros cargado y lo que hace con el progreso de un jugador:
//! cumplir criterios ante un suceso, dar recompensas y decir qué logros ve.

use std::collections::{BTreeSet, HashMap};

use crate::domain::advancement::{AdvancementDef, ProgressEvent};
use crate::domain::layout;
use crate::domain::progress::PlayerProgress;

/// Lo que cambió al aplicar un suceso.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Awarded {
    /// Índices de los logros que se acaban de completar.
    pub completed: Vec<usize>,
    /// Logros con algún criterio nuevo (para reenviar su progreso).
    pub touched: Vec<usize>,
    /// Recetas de las recompensas, para desbloquear.
    pub recipes: Vec<String>,
    pub experience: i32,
}

/// Todos los logros, con el árbol y sus posiciones.
#[derive(Debug, Clone, Default)]
pub struct ProgressService {
    pub defs: Vec<AdvancementDef>,
    index: HashMap<String, usize>,
    children: Vec<Vec<usize>>,
}

impl ProgressService {
    /// Monta el árbol y coloca cada raíz con `TreeNodePosition`.
    pub fn new(mut defs: Vec<AdvancementDef>) -> Self {
        defs.sort_by(|a, b| a.id.cmp(&b.id));
        let index: HashMap<String, usize> = defs
            .iter()
            .enumerate()
            .map(|(at, def)| (def.id.clone(), at))
            .collect();
        let mut children = vec![Vec::new(); defs.len()];
        for (at, def) in defs.iter().enumerate() {
            if let Some(parent) = def.parent.as_ref().and_then(|parent| index.get(parent)) {
                children[*parent].push(at);
            }
        }
        let mut service = Self {
            defs,
            index,
            children,
        };
        service.place();
        service
    }

    /// Hijos con pantalla; los que no la tienen se saltan y suben sus hijos.
    fn visible_children(&self, at: usize) -> Vec<usize> {
        let mut out = Vec::new();
        for &child in &self.children[at] {
            if self.defs[child].display.is_some() {
                out.push(child);
            } else {
                out.extend(self.visible_children(child));
            }
        }
        out
    }

    fn place(&mut self) {
        let roots: Vec<usize> = (0..self.defs.len())
            .filter(|at| self.defs[*at].parent.is_none() && self.defs[*at].display.is_some())
            .collect();
        for root in roots {
            let positions = layout::layout(root, &|at| self.visible_children(at));
            for (at, x, y) in positions {
                if let Some(display) = self.defs[at].display.as_mut() {
                    display.x = x;
                    display.y = y;
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn is_done(&self, progress: &PlayerProgress, at: usize) -> bool {
        let def = &self.defs[at];
        def.is_done(&progress.done_criteria(&def.id))
    }

    /// Cumple los criterios que encajan con el suceso (`CriterionTrigger.trigger`).
    pub fn apply(&self, progress: &mut PlayerProgress, event: &ProgressEvent, now: i64) -> Awarded {
        let mut awarded = Awarded::default();
        for (at, def) in self.defs.iter().enumerate() {
            let was_done = def.is_done(&progress.done_criteria(&def.id));
            if was_done {
                continue;
            }
            let mut touched = false;
            for (name, trigger) in &def.criteria {
                if !progress.criterion_done(&def.id, name) && trigger.matches(event) {
                    progress.complete_criterion(&def.id, name, now);
                    touched = true;
                }
            }
            if touched {
                awarded.touched.push(at);
                if def.is_done(&progress.done_criteria(&def.id)) {
                    awarded.completed.push(at);
                    awarded.recipes.extend(def.rewards.recipes.iter().cloned());
                    awarded.experience += def.rewards.experience;
                }
            }
        }
        awarded
    }

    /// `/advancement grant`: da todos los criterios de un logro.
    pub fn grant(&self, progress: &mut PlayerProgress, at: usize, now: i64) -> Awarded {
        let mut awarded = Awarded::default();
        let def = &self.defs[at];
        if def.is_done(&progress.done_criteria(&def.id)) {
            return awarded;
        }
        for (name, _) in &def.criteria {
            progress.complete_criterion(&def.id, name, now);
        }
        awarded.touched.push(at);
        awarded.completed.push(at);
        awarded.recipes.extend(def.rewards.recipes.iter().cloned());
        awarded.experience += def.rewards.experience;
        awarded
    }

    /// Logros que el jugador ve (`AdvancementVisibilityEvaluator`): las raíces, lo
    /// hecho y lo que cuelga hasta dos niveles de algo hecho; los ocultos solo hechos.
    pub fn visible(&self, progress: &PlayerProgress) -> BTreeSet<usize> {
        let mut visible = BTreeSet::new();
        let roots: Vec<usize> = (0..self.defs.len())
            .filter(|at| self.defs[*at].parent.is_none() && self.defs[*at].display.is_some())
            .collect();
        for root in roots {
            self.walk_visible(root, progress, 0, &mut visible);
        }
        visible
    }

    /// `depth` cuenta los niveles sin hacer desde el último hecho.
    fn walk_visible(&self, at: usize, progress: &PlayerProgress, depth: usize, out: &mut BTreeSet<usize>) {
        let done = self.is_done(progress, at);
        let def = &self.defs[at];
        let hidden = def.display.as_ref().is_some_and(|display| display.hidden);
        let is_root = def.parent.is_none();
        if !(done || (!hidden && (is_root || depth <= 2))) {
            return;
        }
        out.insert(at);
        let next = if done { 0 } else { depth + 1 };
        for child in self.visible_children(at) {
            self.walk_visible(child, progress, next.max(1), out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::advancement::{Display, Frame, ItemPredicate, Rewards, Trigger};

    fn def(id: &str, parent: Option<&str>, item: i32, recipes: Vec<&str>) -> AdvancementDef {
        AdvancementDef {
            id: id.into(),
            parent: parent.map(str::to_owned),
            display: Some(Display {
                title: serde_json::json!({"translate": id}),
                description: serde_json::json!(""),
                icon: (1, 1),
                frame: Frame::Task,
                background: None,
                show_toast: true,
                announce_to_chat: true,
                hidden: false,
                x: 0.0,
                y: 0.0,
            }),
            criteria: vec![(
                "has".into(),
                Trigger::InventoryChanged {
                    items: vec![ItemPredicate {
                        items: Some(vec![item]),
                        ..ItemPredicate::default()
                    }],
                },
            )],
            requirements: vec![vec!["has".into()]],
            rewards: Rewards {
                recipes: recipes.into_iter().map(str::to_owned).collect(),
                experience: 0,
            },
            sends_telemetry: false,
        }
    }

    #[test]
    fn criteria_complete_and_unlock_rewards() {
        let service = ProgressService::new(vec![
            def("minecraft:story/root", None, 10, vec![]),
            def("minecraft:story/mine_stone", Some("minecraft:story/root"), 20, vec!["minecraft:furnace"]),
        ]);
        let mut progress = PlayerProgress::default();
        let awarded = service.apply(&mut progress, &ProgressEvent::InventoryChanged { items: &[(20, 1)] }, 5);
        assert_eq!(awarded.completed.len(), 1);
        assert_eq!(awarded.recipes, vec!["minecraft:furnace".to_owned()]);
        // Ya hecho: no se da dos veces.
        let again = service.apply(&mut progress, &ProgressEvent::InventoryChanged { items: &[(20, 1)] }, 6);
        assert!(again.completed.is_empty());
        let visible = service.visible(&progress);
        assert_eq!(visible.len(), 2);
        let child = service.find("minecraft:story/mine_stone").unwrap();
        assert_eq!(service.defs[child].display.as_ref().unwrap().x, 1.0);
    }
}
