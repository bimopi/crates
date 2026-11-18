// Progresión de la sesión (fase 6): entrada y salida, logros, libro de recetas,
// estadísticas y el guardado del progreso del jugador.

/// Cada cuánto se guarda el progreso del jugador si cambió.
const PROGRESS_SAVE_INTERVAL: Duration = Duration::from_secs(2);

/// Pestaña del libro de recetas (`recipe_book_category`) de cada receta.
fn book_category(entry: &crate::domain::crafting::RecipeEntry) -> Option<i32> {
    use crate::domain::crafting::{CookingKind, Recipe};
    Some(match &entry.recipe {
        Recipe::Shaped { .. } | Recipe::Shapeless { .. } | Recipe::Transmute { .. } => {
            match entry.category.as_str() {
                "building" => 0,
                "redstone" => 1,
                "equipment" => 2,
                _ => 3,
            }
        }
        Recipe::Cooking { kind, .. } => match (kind, entry.category.as_str()) {
            (CookingKind::Smelting, "food") => 4,
            (CookingKind::Smelting, "blocks") => 5,
            (CookingKind::Smelting, _) => 6,
            (CookingKind::Blasting, "blocks") => 7,
            (CookingKind::Blasting, _) => 8,
            (CookingKind::Smoking, _) => 9,
            (CookingKind::Campfire, _) => 12,
        },
        Recipe::Stonecutting { .. } => 10,
        Recipe::SmithingTransform { .. } => 11,
        _ => return None,
    })
}

/// La receta como la enseña el libro, si es de las que salen en él.
fn recipe_display(
    recipes: &crate::domain::crafting::Recipes,
    index: usize,
    highlight: bool,
) -> Option<crate::domain::progression_packets::RecipeDisplayWire> {
    use crate::domain::crafting::Recipe;
    use crate::domain::progression_packets::{RecipeDisplayKind, RecipeDisplayWire};
    let entry = recipes.entries.get(index)?;
    let category = book_category(entry)?;
    let (display, requirements) = match &entry.recipe {
        Recipe::Shaped {
            width,
            height,
            cells,
            result,
        } => (
            RecipeDisplayKind::Shaped {
                width: *width as i32,
                height: *height as i32,
                ingredients: cells
                    .iter()
                    .map(|cell| cell.as_ref().map(|ingredient| ingredient.0.clone()).unwrap_or_default())
                    .collect(),
                result: result.create(),
            },
            Some(cells.iter().flatten().map(|ingredient| ingredient.0.clone()).collect()),
        ),
        Recipe::Shapeless { ingredients, result } => (
            RecipeDisplayKind::Shapeless {
                ingredients: ingredients.iter().map(|ingredient| ingredient.0.clone()).collect(),
                result: result.create(),
            },
            Some(ingredients.iter().map(|ingredient| ingredient.0.clone()).collect()),
        ),
        Recipe::Cooking {
            ingredient,
            result,
            experience,
            time,
            ..
        } => (
            RecipeDisplayKind::Furnace {
                ingredient: ingredient.0.clone(),
                result: result.create(),
                duration: *time,
                experience: *experience,
            },
            Some(vec![ingredient.0.clone()]),
        ),
        Recipe::Stonecutting { ingredient, result } => (
            RecipeDisplayKind::Stonecutter {
                input: ingredient.0.clone(),
                result: result.create(),
            },
            None,
        ),
        Recipe::SmithingTransform {
            template,
            base,
            addition,
            result,
        } => (
            RecipeDisplayKind::Smithing {
                template: template.0.clone(),
                base: base.0.clone(),
                addition: addition.0.clone(),
                result: result.create(),
            },
            None,
        ),
        _ => return None,
    };
    let group = if entry.group.is_empty() {
        None
    } else {
        // Un número estable por nombre de grupo: el cliente solo los compara.
        Some(
            entry
                .group
                .bytes()
                .fold(17i32, |hash, byte| hash.wrapping_mul(31).wrapping_add(i32::from(byte)))
                & 0x3fff_ffff,
        )
    };
    Some(RecipeDisplayWire {
        id: index as i32,
        display,
        group,
        category,
        requirements,
        notification: entry.show_notification && highlight,
        highlight,
    })
}

/// `RecipeManager.propertySets`: lo que el cliente deja poner en cada casilla de
/// hornos, herrería y soporte de pociones.
fn property_sets(recipes: &crate::domain::crafting::Recipes) -> Vec<(String, Vec<i32>)> {
    use crate::domain::crafting::{CookingKind, Recipe};
    let mut sets: Vec<(&str, std::collections::BTreeSet<i32>)> = [
        "smithing_base",
        "smithing_template",
        "smithing_addition",
        "furnace_input",
        "blast_furnace_input",
        "smoker_input",
        "campfire_input",
        "brewing_input",
        "brewing_reagent",
    ]
    .into_iter()
    .map(|key| (key, std::collections::BTreeSet::new()))
    .collect();
    let mut add = |key: &str, items: &[i32]| {
        if let Some((_, set)) = sets.iter_mut().find(|(name, _)| *name == key) {
            set.extend(items.iter().copied());
        }
    };
    for entry in &recipes.entries {
        match &entry.recipe {
            Recipe::SmithingTransform { template, base, addition, .. }
            | Recipe::SmithingTrim { template, base, addition, .. } => {
                add("smithing_template", &template.0);
                add("smithing_base", &base.0);
                add("smithing_addition", &addition.0);
            }
            Recipe::Cooking { kind, ingredient, .. } => {
                let key = match kind {
                    CookingKind::Smelting => "furnace_input",
                    CookingKind::Blasting => "blast_furnace_input",
                    CookingKind::Smoking => "smoker_input",
                    CookingKind::Campfire => "campfire_input",
                };
                add(key, &ingredient.0);
            }
            Recipe::Brewing { input, reagent, .. } => {
                add("brewing_input", &input.0);
                add("brewing_reagent", &reagent.0);
            }
            _ => {}
        }
    }
    sets.into_iter()
        .map(|(key, set)| (format!("minecraft:{key}"), set.into_iter().collect()))
        .collect()
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|time| time.as_millis() as i64)
        .unwrap_or(0)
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
    /// Al entrar: progreso guardado, experiencia, libro de recetas y logros.
    fn join_phase6(&mut self) -> Result<(), SessionError> {
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let seed = self.phase6.next_random() as i32;
        self.phase6.extras = gameplay.load_player(&self.player_name, seed);
        self.phase6.loaded = true;
        self.send_experience()?;
        // Recetas del cortapiedras, para que el cliente enseñe sus botones.
        let stonecutter = gameplay
            .recipes
            .entries
            .iter()
            .filter_map(|entry| match &entry.recipe {
                crate::domain::crafting::Recipe::Stonecutting { ingredient, result } => {
                    Some((ingredient.0.clone(), result.create()))
                }
                _ => None,
            })
            .collect();
        self.send_progression(crate::domain::progression_packets::ProgressionPacket::UpdateRecipes {
            property_sets: property_sets(&gameplay.recipes),
            stonecutter,
        })?;
        self.send_progression(crate::domain::progression_packets::ProgressionPacket::RecipeBookSettings(
            self.phase6.extras.progress.recipes.settings,
        ))?;
        let known: Vec<String> = self.phase6.extras.progress.recipes.known.iter().cloned().collect();
        let entries = known
            .iter()
            .filter_map(|id| gameplay.recipes.index_of(id))
            .filter_map(|index| {
                let highlight = self
                    .phase6
                    .extras
                    .progress
                    .recipes
                    .highlight
                    .contains(&gameplay.recipes.entries[index].id);
                recipe_display(&gameplay.recipes, index, highlight).map(|mut wire| {
                    wire.notification = false;
                    wire
                })
            })
            .collect();
        self.send_progression(crate::domain::progression_packets::ProgressionPacket::RecipeBookAdd {
            entries,
            replace: true,
        })?;
        self.send_advancements(true, &[])?;
        self.phase6.extras.progress.stats.add_custom("leave_game", 0);
        self.check_inventory_trigger()
    }

    /// Al salir: el menú abierto y la rejilla vuelven al inventario, y se guarda.
    fn leave_phase6(&mut self) {
        if !self.phase6.loaded {
            return;
        }
        if let Some(mut open) = self.phase6.menu.take() {
            self.load_menu_container(&mut open);
            let mut leftovers = open.menu.take_leftovers(&mut self.inventory);
            self.store_menu_container(&open);
            leftovers.extend(self.phase6.player_menu.take_leftovers(&mut self.inventory));
            for stack in leftovers {
                let _ = self.inventory.give(stack);
            }
        } else {
            for stack in self.phase6.player_menu.take_leftovers(&mut self.inventory) {
                let _ = self.inventory.give(stack);
            }
        }
        let carried = self.inventory.carried();
        if !carried.is_empty() {
            let _ = self.inventory.give(carried);
            self.inventory.set_carried(ItemStack::empty());
        }
        self.phase6.extras.progress.stats.add_custom("leave_game", 1);
        self.flush_play_time();
        if let Some(gameplay) = self.gameplay {
            gameplay.save_player(&self.player_name, &self.phase6.extras);
        }
    }

    /// Tiempo jugado: tics (20 por segundo) desde la última vez.
    fn flush_play_time(&mut self) {
        let ticks = (self.phase6.play_time_at.elapsed().as_millis() / 50) as i32;
        if ticks <= 0 {
            return;
        }
        self.phase6.play_time_at += Duration::from_millis(ticks as u64 * 50);
        let stats = &mut self.phase6.extras.progress.stats;
        stats.add_custom("play_time", ticks);
        stats.add_custom("total_world_time", ticks);
        stats.add_custom("time_since_death", ticks);
        stats.add_custom("time_since_rest", ticks);
        self.phase6.dirty = true;
    }

    /// Cada vuelta del bucle: menú abierto, disparadores y guardado.
    fn tick_phase6(&mut self) -> Result<(), SessionError> {
        if !self.phase6.loaded || self.gameplay.is_none() {
            return Ok(());
        }
        self.tick_menu()?;
        self.check_inventory_trigger()?;
        if self.phase6.last_save.elapsed() >= PROGRESS_SAVE_INTERVAL {
            self.phase6.last_save = Instant::now();
            self.flush_play_time();
            if self.phase6.dirty {
                self.phase6.dirty = false;
                if let Some(gameplay) = self.gameplay {
                    gameplay.save_player(&self.player_name, &self.phase6.extras);
                }
            }
        }
        Ok(())
    }

    /// `inventory_changed`: si cambió el inventario, se prueban los criterios.
    fn check_inventory_trigger(&mut self) -> Result<(), SessionError> {
        let items: Vec<(i32, i32)> = self
            .inventory
            .menu_slots()
            .iter()
            .enumerate()
            .filter(|(slot, stack)| *slot >= 5 && !stack.is_empty())
            .map(|(_, stack)| (stack.item_id, stack.count))
            .collect();
        if items == self.phase6.inventory_seen {
            return Ok(());
        }
        self.phase6.inventory_seen = items.clone();
        self.progress_event(&mc_progress::domain::ProgressEvent::InventoryChanged { items: &items })
    }

    /// Prueba un suceso contra los logros y da lo que toque.
    fn progress_event(&mut self, event: &mc_progress::domain::ProgressEvent) -> Result<(), SessionError> {
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        if gameplay.advancements.is_empty() {
            return Ok(());
        }
        let awarded = gameplay
            .advancements
            .apply(&mut self.phase6.extras.progress, event, now_millis());
        if awarded.touched.is_empty() {
            return Ok(());
        }
        self.phase6.dirty = true;
        for &at in &awarded.completed {
            let def = &gameplay.advancements.defs[at];
            if let Some(display) = &def.display {
                if display.announce_to_chat {
                    let name = def.id.rsplit('/').next().unwrap_or(&def.id).replace('_', " ");
                    let text = format!("{} ha conseguido el logro [{}]", self.player_name, name);
                    self.broadcast_system(text)?;
                }
            }
        }
        self.send_advancements(false, &awarded.touched)?;
        self.award_experience(awarded.experience)?;
        if !awarded.recipes.is_empty() {
            self.unlock_recipes(&awarded.recipes)?;
        }
        Ok(())
    }

    /// Añade recetas al libro (`awardRecipes`) y lanza `recipe_unlocked`.
    fn unlock_recipes(&mut self, recipes: &[String]) -> Result<(), SessionError> {
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let added = self.phase6.extras.progress.recipes.add(recipes);
        if added.is_empty() {
            return Ok(());
        }
        self.phase6.dirty = true;
        let entries: Vec<_> = added
            .iter()
            .filter_map(|id| gameplay.recipes.index_of(id))
            .filter_map(|index| recipe_display(&gameplay.recipes, index, true))
            .collect();
        if !entries.is_empty() {
            self.send_progression(crate::domain::progression_packets::ProgressionPacket::RecipeBookAdd {
                entries,
                replace: false,
            })?;
        }
        for recipe in added {
            self.progress_event(&mc_progress::domain::ProgressEvent::RecipeUnlocked { recipe: &recipe })?;
        }
        Ok(())
    }

    /// Logro más cercano hacia arriba que el cliente ve (los que no tienen pantalla se saltan).
    fn visible_parent(&self, at: usize, visible: &std::collections::BTreeSet<usize>) -> Option<String> {
        let gameplay = self.gameplay?;
        let mut parent = gameplay.advancements.defs[at].parent.clone();
        while let Some(id) = parent {
            let index = gameplay.advancements.find(&id)?;
            if visible.contains(&index) {
                return Some(id);
            }
            parent = gameplay.advancements.defs[index].parent.clone();
        }
        None
    }

    /// `PlayerAdvancements.flushDirty`: logros nuevos a la vista, los que dejan de
    /// verse y el progreso de los tocados.
    fn send_advancements(&mut self, reset: bool, touched: &[usize]) -> Result<(), SessionError> {
        use crate::domain::progression_packets::{AdvancementWire, DisplayWire, ProgressionPacket};
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let service = &gameplay.advancements;
        let visible = service.visible(&self.phase6.extras.progress);
        let previous = if reset {
            std::collections::BTreeSet::new()
        } else {
            self.phase6.visible.clone()
        };
        let added: Vec<usize> = visible.difference(&previous).copied().collect();
        let removed: Vec<String> = previous
            .difference(&visible)
            .map(|at| service.defs[*at].id.clone())
            .collect();
        let mut progress_for: std::collections::BTreeSet<usize> = added.iter().copied().collect();
        progress_for.extend(touched.iter().copied().filter(|at| visible.contains(at)));
        if !reset && added.is_empty() && removed.is_empty() && progress_for.is_empty() {
            return Ok(());
        }
        let added_wire = added
            .iter()
            .map(|&at| {
                let def = &service.defs[at];
                AdvancementWire {
                    id: def.id.clone(),
                    parent: self.visible_parent(at, &visible),
                    display: def.display.as_ref().map(|display| DisplayWire {
                        title: display.title.to_string(),
                        description: display.description.to_string(),
                        icon: ItemStack::new(display.icon.0, display.icon.1),
                        frame: display.frame.id(),
                        background: display.background.clone(),
                        show_toast: display.show_toast,
                        hidden: display.hidden,
                        x: display.x,
                        y: display.y,
                    }),
                    requirements: def.requirements.clone(),
                    sends_telemetry: def.sends_telemetry,
                }
            })
            .collect();
        let progress = progress_for
            .iter()
            .map(|&at| {
                let def = &service.defs[at];
                let done = self.phase6.extras.progress.criteria.get(&def.id);
                let criteria = def
                    .criteria
                    .iter()
                    .map(|(name, _)| (name.clone(), done.and_then(|done| done.get(name).copied())))
                    .collect();
                (def.id.clone(), criteria)
            })
            .collect();
        self.phase6.visible = visible;
        self.send_progression(ProgressionPacket::UpdateAdvancements {
            reset,
            added: added_wire,
            removed,
            progress,
            show: !reset,
        })
    }

    /// `ClientCommand` 1 (pedir estadísticas): todas las del jugador.
    fn send_stats(&mut self) -> Result<(), SessionError> {
        self.flush_play_time();
        let stats: Vec<(i32, i32, i32)> = self
            .phase6
            .extras
            .progress
            .stats
            .all()
            .map(|((kind, id), value)| (kind.id(), id, value))
            .collect();
        self.phase6.extras.progress.stats.take_dirty();
        self.send_progression(crate::domain::progression_packets::ProgressionPacket::AwardStats(stats))
    }

    /// Estadística de usar un bloque o mesa (`interact_with_*`, `open_chest`...).
    fn note_interaction(&mut self, block: &str) -> Result<(), SessionError> {
        let stat = match block {
            "chest" => "open_chest",
            "trapped_chest" => "trigger_trapped_chest",
            "ender_chest" => "open_enderchest",
            "barrel" => "open_barrel",
            "furnace" => "interact_with_furnace",
            "blast_furnace" => "interact_with_blast_furnace",
            "smoker" => "interact_with_smoker",
            "crafting_table" => "interact_with_crafting_table",
            "hopper" => "inspect_hopper",
            "dispenser" => "inspect_dispenser",
            "dropper" => "inspect_dropper",
            "brewing_stand" => "interact_with_brewingstand",
            "anvil" | "chipped_anvil" | "damaged_anvil" => "interact_with_anvil",
            "grindstone" => "interact_with_grindstone",
            "smithing_table" => "interact_with_smithing_table",
            "stonecutter" => "interact_with_stonecutter",
            "loom" => "interact_with_loom",
            "cartography_table" => "interact_with_cartography_table",
            name if name.ends_with("shulker_box") => "open_shulker_box",
            _ => return Ok(()),
        };
        self.phase6.extras.progress.stats.add_custom(stat, 1);
        self.phase6.dirty = true;
        Ok(())
    }

    /// Estadística `used` de un objeto (colocar un bloque, comer...).
    fn note_used(&mut self, item_id: i32) {
        if item_id <= 0 {
            return;
        }
        self.phase6
            .extras
            .progress
            .stats
            .add((mc_progress::domain::StatType::Used, item_id), 1);
        self.phase6.dirty = true;
    }

    /// Paquetes de la fase 6 que llegan del cliente.
    fn handle_progression(
        &mut self,
        packet: crate::domain::progression_packets::ProgressionServerbound,
    ) -> Result<(), SessionError> {
        use crate::domain::progression_packets::ProgressionServerbound;
        match packet {
            ProgressionServerbound::RenameItem { name } => self.rename_in_anvil(name),
            ProgressionServerbound::SeenAdvancements { .. } => Ok(()),
            ProgressionServerbound::RecipeBookChangeSettings { book, open, filtering } => {
                if let Ok(book) = usize::try_from(book) {
                    if book < 4 {
                        self.phase6.extras.progress.recipes.settings[book] = (open, filtering);
                        self.phase6.dirty = true;
                    }
                }
                Ok(())
            }
            ProgressionServerbound::RecipeBookSeenRecipe { recipe } => {
                if let Some(id) = self
                    .gameplay
                    .and_then(|gameplay| gameplay.recipes.entries.get(recipe as usize))
                    .map(|entry| entry.id.clone())
                {
                    self.phase6.extras.progress.recipes.highlight.remove(&id);
                    self.phase6.dirty = true;
                }
                Ok(())
            }
            ProgressionServerbound::PlaceRecipe {
                container_id,
                recipe,
                use_max,
            } => self.place_recipe(container_id, recipe, use_max),
        }
    }

    /// `ServerPlaceRecipe`: pulsar una receta del libro pone sus ingredientes en la
    /// rejilla, sacados del inventario (uno de cada, o todos los que se puedan).
    fn place_recipe(&mut self, container_id: i32, recipe: i32, use_max: bool) -> Result<(), SessionError> {
        use crate::domain::crafting::Recipe;
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        if container_id != self.current_menu_id() {
            return Ok(());
        }
        let Some(entry) = gameplay.recipes.entries.get(recipe as usize) else {
            return Ok(());
        };
        if !self.creative && !self.phase6.extras.progress.recipes.contains(&entry.id) {
            return Ok(());
        }
        let (grid_width, grid_start) = match self.phase6.menu.as_ref().map(|open| open.menu.kind) {
            None => (2usize, 1usize),
            Some(MenuKind::Crafting) => (3, 1),
            _ => return Ok(()),
        };
        // Casillas del patrón dentro de la rejilla (arriba a la izquierda).
        let cells: Vec<Option<crate::domain::crafting::Ingredient>> = match &entry.recipe {
            Recipe::Shaped { width, height, cells, .. } => {
                if *width > grid_width || *height > grid_width {
                    return Ok(());
                }
                let mut placed = vec![None; grid_width * grid_width];
                for y in 0..*height {
                    for x in 0..*width {
                        placed[y * grid_width + x] = cells[y * width + x].clone();
                    }
                }
                placed
            }
            Recipe::Shapeless { ingredients, .. } => {
                if ingredients.len() > grid_width * grid_width {
                    return Ok(());
                }
                let mut placed: Vec<_> = ingredients.iter().cloned().map(Some).collect();
                placed.resize(grid_width * grid_width, None);
                placed
            }
            _ => return Ok(()),
        };
        // Primero la rejilla vuelve al inventario.
        let grid_slots: Vec<usize> = (0..grid_width * grid_width).map(|cell| grid_start + cell).collect();
        let mut returned = Vec::new();
        for &slot in &grid_slots {
            let stack = self.menu_slot(slot);
            if !stack.is_empty() {
                returned.push(stack);
                self.set_menu_slot(slot, ItemStack::empty());
            }
        }
        for stack in returned {
            if !self.inventory.give(stack).stored {
                if let Some(position) = self.feet_block() {
                    self.spawn_drop(position, stack)?;
                }
            }
        }
        let sets = if use_max { 64 } else { 1 };
        for _ in 0..sets {
            let mut placed_any = false;
            for (cell, ingredient) in cells.iter().enumerate() {
                let Some(ingredient) = ingredient else {
                    continue;
                };
                let slot = grid_slots[cell];
                let current = self.menu_slot(slot);
                if !current.is_empty() && current.count >= current.max_stack_size() {
                    continue;
                }
                let source = (9..45).find(|player_slot| {
                    let stack = self.inventory.slot(*player_slot);
                    ingredient.test(stack) && (current.is_empty() || stack.same_item_components(current))
                });
                let Some(source) = source else {
                    continue;
                };
                let stack = self.inventory.slot(source);
                self.inventory.set_slot(source, stack.shrink(1));
                let next = if current.is_empty() {
                    stack.with_count(1)
                } else {
                    current.with_count(current.count + 1)
                };
                self.set_menu_slot(slot, next);
                placed_any = true;
            }
            if !placed_any {
                break;
            }
        }
        let env = self.menu_env();
        match self.phase6.menu.as_mut() {
            Some(open) => open.menu.refresh(&env, &mut self.inventory),
            None => self.phase6.player_menu.refresh(&env, &mut self.inventory),
        }
        self.send_full_menu()?;
        if self.phase6.menu.is_some() {
            self.send_inventory()?;
        }
        Ok(())
    }

    fn menu_slot(&self, slot: usize) -> ItemStack {
        match &self.phase6.menu {
            Some(open) => open.menu.get(&self.inventory, slot),
            None => self.inventory.slot(slot),
        }
    }

    fn set_menu_slot(&mut self, slot: usize, stack: ItemStack) {
        match self.phase6.menu.as_mut() {
            Some(open) => {
                if let Some(entry) = open.menu.container.get_mut(slot) {
                    *entry = stack;
                }
            }
            None => {
                self.inventory.set_slot(slot, stack);
            }
        }
    }
}
