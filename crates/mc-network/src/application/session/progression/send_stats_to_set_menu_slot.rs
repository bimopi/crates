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
