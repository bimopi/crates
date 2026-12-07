
/// Nombre corto de la dimensión para `block-entities.txt`. El overworld no se escribe.
fn dimension_token(dimension: Dimension) -> Option<&'static str> {
    match dimension {
        Dimension::Overworld => None,
        Dimension::Nether => Some("the_nether"),
        Dimension::End => Some("the_end"),
    }
}

impl BlockEntities {
    pub fn get(&self, dimension: Dimension, position: BlockCoord) -> Option<&BlockEntity> {
        self.map.get(&(dimension, position))
    }

    pub fn get_mut(
        &mut self,
        dimension: Dimension,
        position: BlockCoord,
    ) -> Option<&mut BlockEntity> {
        self.dirty = true;
        self.map.get_mut(&(dimension, position))
    }

    /// La entidad de `position` en `dimension`; se crea vacía si no existe o era de otro tipo.
    pub fn get_or_create(
        &mut self,
        dimension: Dimension,
        position: BlockCoord,
        kind: ContainerBlock,
    ) -> &mut BlockEntity {
        self.dirty = true;
        let entry = self
            .map
            .entry((dimension, position))
            .or_insert_with(|| BlockEntity::new(kind));
        if entry.kind != kind {
            *entry = BlockEntity::new(kind);
        }
        entry
    }

    pub fn insert(&mut self, dimension: Dimension, position: BlockCoord, entity: BlockEntity) {
        self.dirty = true;
        self.map.insert((dimension, position), entity);
    }

    pub fn remove(&mut self, dimension: Dimension, position: BlockCoord) -> Option<BlockEntity> {
        let removed = self.map.remove(&(dimension, position));
        if removed.is_some() {
            self.dirty = true;
        }
        removed
    }

    /// Posiciones con entidad en una sola dimensión.
    pub fn positions_in(&self, dimension: Dimension) -> Vec<BlockCoord> {
        self.map
            .keys()
            .filter(|(stored, _)| *stored == dimension)
            .map(|(_, position)| *position)
            .collect()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// ¿Hay algo nuevo que guardar? Lo deja a falso.
    /// Hay cambios sin guardar, sin consumirlos (el guardado de texto los consume después).
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Un tic de tolva en `position`: empuja un objeto hacia donde mira y tira de uno
    /// del contenedor de encima, siempre en la misma dimensión. `facing` y `enabled`
    /// salen del estado del bloque.
    pub fn tick_hopper(
        &mut self,
        dimension: Dimension,
        position: BlockCoord,
        facing: &str,
        enabled: bool,
    ) -> bool {
        let key = (dimension, position);
        let Some(hopper) = self.map.get_mut(&key) else {
            return false;
        };
        hopper.hopper_cooldown -= 1;
        if hopper.hopper_cooldown > 0 || !enabled {
            return false;
        }
        hopper.hopper_cooldown = 0;
        let mut moved = false;
        // Empujar.
        let target_pos = position.offset(facing_offset(facing));
        let target = (dimension, target_pos);
        if target_pos != position && self.map.contains_key(&target) {
            let from_above = facing == "down";
            let items = self.map[&key].items.clone();
            for (slot, stack) in items.iter().enumerate() {
                if stack.is_empty() {
                    continue;
                }
                let inserted = self.map.get_mut(&target).is_some_and(|entity| {
                    let was_empty = entity.is_empty();
                    let ok = insert_one(entity, *stack, from_above);
                    // `HopperBlockEntity.tryMoveInItem`: una tolva vacía que recibe un objeto
                    // espera antes de empujarlo, para que no cruce una cadena entera en un tic.
                    if ok
                        && was_empty
                        && entity.kind == ContainerBlock::Hopper
                        && entity.hopper_cooldown <= HOPPER_COOLDOWN
                    {
                        entity.hopper_cooldown = HOPPER_COOLDOWN;
                    }
                    ok
                });
                if inserted {
                    if let Some(hopper) = self.map.get_mut(&key) {
                        hopper.items[slot] = stack.shrink(1);
                    }
                    moved = true;
                    break;
                }
            }
        }
        // Tirar del de encima.
        let above = (dimension, position.offset((0, 1, 0)));
        if let Some(source) = self.map.get(&above) {
            let slots = extract_slots(source);
            let source_items = source.items.clone();
            for slot in slots {
                let stack = source_items[slot];
                if stack.is_empty() {
                    continue;
                }
                let inserted = self
                    .map
                    .get_mut(&key)
                    .is_some_and(|hopper| insert_one(hopper, stack, true));
                if inserted {
                    if let Some(source) = self.map.get_mut(&above) {
                        source.items[slot] = stack.shrink(1);
                    }
                    moved = true;
                    break;
                }
            }
        }
        if moved {
            if let Some(hopper) = self.map.get_mut(&key) {
                hopper.hopper_cooldown = HOPPER_COOLDOWN;
            }
            self.dirty = true;
        }
        moved
    }

    /// Mete una pila en la tolva de `position` (objetos del suelo que caen encima).
    /// Devuelve lo que no cupo.
    pub fn hopper_absorb(
        &mut self,
        dimension: Dimension,
        position: BlockCoord,
        stack: ItemStack,
    ) -> ItemStack {
        let Some(hopper) = self.map.get_mut(&(dimension, position)) else {
            return stack;
        };
        let mut left = stack;
        while !left.is_empty() && insert_one(hopper, left, true) {
            left = left.shrink(1);
        }
        if left != stack {
            self.dirty = true;
        }
        left
    }

    pub fn render(&self) -> String {
        let mut keys: Vec<&(Dimension, BlockCoord)> = self.map.keys().collect();
        keys.sort_by_key(|(dimension, position)| {
            (dimension.index(), position.x, position.y, position.z)
        });
        let mut text = format!("{FORMAT_HEADER}\n");
        for (dimension, position) in keys {
            let entity = &self.map[&(*dimension, *position)];
            let mut fields = vec![format!(
                "items={}",
                text_format::encode_items(&entity.items)
            )];
            if let ContainerBlock::Furnace(_) = entity.kind {
                let state = entity.furnace;
                fields.push(format!(
                    "furnace={}/{}/{}/{}/{}",
                    state.lit_time,
                    state.lit_duration,
                    state.cooking_progress,
                    state.cooking_total,
                    state.stored_xp
                ));
            }
            if entity.kind == ContainerBlock::Brewing {
                let state = entity.brewing;
                fields.push(format!(
                    "brewing={}/{}/{}",
                    state.brew_time, state.fuel, state.ingredient
                ));
            }
            if let Some((table, seed)) = &entity.loot_table {
                fields.push(format!("loot={table}/{seed}"));
            }
            if let Some(token) = dimension_token(*dimension) {
                fields.push(format!("dim={token}"));
            }
            text.push_str(&format!(
                "{} {} {} {} {}\n",
                position.x,
                position.y,
                position.z,
                entity.kind.tag(),
                fields.join(";")
            ));
        }
        text
    }

    /// Lee `block-entities.txt`. Las líneas que no se entienden se saltan.
    pub fn parse(text: &str) -> Self {
        let mut entities = Self::default();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let (Some(x), Some(y), Some(z), Some(kind)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let (Ok(x), Ok(y), Ok(z)) = (x.parse(), y.parse(), z.parse()) else {
                continue;
            };
            let Some(kind) = ContainerBlock::from_tag(kind) else {
                continue;
            };
            let mut entity = BlockEntity::new(kind);
            let mut dimension = Dimension::Overworld;
            for field in parts.next().unwrap_or("").split(';') {
                let (key, value) = field.split_once('=').unwrap_or((field, ""));
                match key {
                    "items" => {
                        for (slot, stack) in
                            text_format::decode_items(value).into_iter().enumerate()
                        {
                            if slot < entity.items.len() {
                                entity.items[slot] = stack;
                            }
                        }
                    }
                    "furnace" => {
                        let numbers: Vec<&str> = value.split('/').collect();
                        let int = |index: usize| {
                            numbers.get(index).and_then(|n| n.parse().ok()).unwrap_or(0)
                        };
                        entity.furnace = FurnaceState {
                            lit_time: int(0),
                            lit_duration: int(1),
                            cooking_progress: int(2),
                            cooking_total: int(3),
                            stored_xp: numbers.get(4).and_then(|n| n.parse().ok()).unwrap_or(0.0),
                        };
                    }
                    "brewing" => {
                        let numbers: Vec<i32> =
                            value.split('/').filter_map(|n| n.parse().ok()).collect();
                        if numbers.len() == 3 {
                            entity.brewing = BrewingState {
                                brew_time: numbers[0],
                                fuel: numbers[1],
                                ingredient: numbers[2],
                            };
                        }
                    }
                    "loot" => {
                        if let Some((table, seed)) = value.rsplit_once('/') {
                            entity.loot_table = Some((table.to_owned(), seed.parse().unwrap_or(0)));
                        }
                    }
                    // Un `dim` que no se reconoce se queda en el overworld, igual que si falta.
                    "dim" => dimension = Dimension::from_key(value).unwrap_or(Dimension::Overworld),
                    _ => {}
                }
            }
            entities
                .map
                .insert((dimension, BlockCoord::new(x, y, z)), entity);
        }
        entities
    }
}
