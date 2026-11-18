// Contenedores de la sesión (fase 6): abrir cofres, hornos y mesas de trabajo,
// los clics de cualquier menú (también la rejilla 2×2 del inventario), cerrar y
// mantener sincronizado lo que ve el cliente (`broadcastChanges` de vanilla).

use crate::domain::containers::MenuKind;

/// De dónde salen las casillas del menú abierto.
#[derive(Debug, Clone, PartialEq)]
enum MenuSource {
    /// Una o dos entidades de bloque (cofre doble: primero la mitad derecha).
    Blocks(Vec<BlockCoord>),
    EnderChest(BlockCoord),
    /// Mesa de trabajo: las casillas son del menú y vuelven al jugador al cerrar.
    Station(BlockCoord),
}

#[derive(Debug, Clone)]
struct OpenMenu {
    menu: crate::domain::containers::menu::Menu,
    source: MenuSource,
}

/// Estado de la fase 6 de una sesión.
struct Phase6 {
    menu: Option<OpenMenu>,
    player_menu: crate::domain::containers::menu::Menu,
    counter: i32,
    /// Lo que el cliente tiene del menú abierto (casillas, cursor y datos).
    remote: Vec<ItemStack>,
    remote_carried: ItemStack,
    remote_data: Vec<i32>,
    extras: crate::application::gameplay::PlayerExtras,
    loaded: bool,
    dirty: bool,
    last_save: Instant,
    /// Logros que el cliente ya tiene.
    visible: std::collections::BTreeSet<usize>,
    /// Último inventario visto, para el disparador `inventory_changed`.
    inventory_seen: Vec<(i32, i32)>,
    /// Tics de juego aún no sumados a las estadísticas de tiempo.
    play_time_at: Instant,
    random: u64,
}

impl Phase6 {
    fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15)
            | 1;
        Self {
            menu: None,
            player_menu: crate::domain::containers::menu::Menu::player(),
            counter: 0,
            remote: Vec::new(),
            remote_carried: ItemStack::empty(),
            remote_data: Vec::new(),
            extras: crate::application::gameplay::PlayerExtras::new(0),
            loaded: false,
            dirty: false,
            last_save: Instant::now(),
            visible: std::collections::BTreeSet::new(),
            inventory_seen: Vec::new(),
            play_time_at: Instant::now(),
            random: seed,
        }
    }

    /// Xorshift64: para la semilla de encantar y las probabilidades del yunque y el compostador.
    fn next_random(&mut self) -> u64 {
        let mut value = self.random;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.random = value;
        value
    }

    fn next_float(&mut self) -> f32 {
        (self.next_random() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Distancia máxima a la que sigue abierto un contenedor (`stillValid`: 8 bloques).
const MENU_REACH_SQUARED: f64 = 64.0;

/// Dirección horizontal a desplazamiento.
fn horizontal_offset(facing: &str) -> Option<(i32, i32, i32)> {
    Some(match facing {
        "north" => (0, 0, -1),
        "south" => (0, 0, 1),
        "west" => (-1, 0, 0),
        "east" => (1, 0, 0),
        _ => return None,
    })
}

/// `Direction.getClockWise` (visto desde arriba).
fn clockwise(facing: &str) -> &'static str {
    match facing {
        "north" => "east",
        "east" => "south",
        "south" => "west",
        _ => "north",
    }
}

fn counter_clockwise(facing: &str) -> &'static str {
    match facing {
        "north" => "west",
        "west" => "south",
        "south" => "east",
        _ => "north",
    }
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
    /// Usa estas recetas, encantamientos, logros y entidades de bloque.
    pub fn with_gameplay(mut self, gameplay: &'a crate::application::gameplay::Gameplay) -> Self {
        self.gameplay = Some(gameplay);
        self
    }

    fn menu_env(&self) -> crate::domain::containers::menu::MenuEnv<'a> {
        let gameplay = self.gameplay;
        crate::domain::containers::menu::MenuEnv {
            recipes: gameplay.map(|gameplay| &gameplay.recipes),
            enchantments: gameplay.map(|gameplay| &gameplay.enchantments),
            creative: self.creative,
            xp_level: self.phase6.extras.experience.level,
        }
    }

    fn block_name(&self, state: i32) -> Option<&'a str> {
        self.gameplay.and_then(|gameplay| gameplay.blocks.block_name(state))
    }

    fn send_progression(
        &mut self,
        packet: crate::domain::progression_packets::ProgressionPacket,
    ) -> Result<(), SessionError> {
        self.send(&ClientboundPacket::Progression(packet))
    }

    fn broadcast_progression(
        &mut self,
        packet: crate::domain::progression_packets::ProgressionPacket,
    ) -> Result<(), SessionError> {
        self.broadcast_packet(&ClientboundPacket::Progression(packet))
    }

    /// Casillas del contenedor según su origen.
    fn load_menu_container(&self, open: &mut OpenMenu) {
        let Some(gameplay) = self.gameplay else {
            return;
        };
        match &open.source {
            MenuSource::Blocks(positions) => {
                let entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
                let mut items = Vec::with_capacity(open.menu.container.len());
                for position in positions {
                    if let Some(entity) = entities.get(*position) {
                        items.extend_from_slice(&entity.items);
                    }
                }
                if items.len() == open.menu.container.len() {
                    open.menu.container = items;
                }
            }
            MenuSource::EnderChest(_) => {
                open.menu.container = self.phase6.extras.ender_chest.clone();
            }
            MenuSource::Station(_) => {}
        }
    }

    /// Devuelve las casillas del menú a su origen.
    fn store_menu_container(&mut self, open: &OpenMenu) {
        let Some(gameplay) = self.gameplay else {
            return;
        };
        match &open.source {
            MenuSource::Blocks(positions) => {
                let mut entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
                let mut at = 0;
                for position in positions {
                    if let Some(entity) = entities.get_mut(*position) {
                        let size = entity.items.len();
                        if let Some(slice) = open.menu.container.get(at..at + size) {
                            entity.items.copy_from_slice(slice);
                        }
                        at += size;
                    }
                }
            }
            MenuSource::EnderChest(_) => {
                if self.phase6.extras.ender_chest != open.menu.container {
                    self.phase6.extras.ender_chest = open.menu.container.clone();
                    self.phase6.dirty = true;
                }
            }
            MenuSource::Station(_) => {}
        }
    }

    /// Lo que el cliente ve ahora del menú abierto (o del propio).
    fn current_menu_slots(&self) -> Vec<ItemStack> {
        match &self.phase6.menu {
            Some(open) => open.menu.all_slots(&self.inventory),
            None => self.phase6.player_menu.all_slots(&self.inventory),
        }
    }

    fn current_menu_id(&self) -> i32 {
        self.phase6.menu.as_ref().map_or(0, |open| open.menu.container_id)
    }

    /// Datos del menú (`ContainerSetData`): hornos y soportes de su entidad, mesas de su estado.
    fn current_menu_data(&self) -> Vec<i32> {
        let Some(open) = &self.phase6.menu else {
            return Vec::new();
        };
        if let (MenuSource::Blocks(positions), Some(gameplay)) = (&open.source, self.gameplay) {
            let entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(entity) = positions.first().and_then(|position| entities.get(*position)) {
                return entity.data_slots();
            }
        }
        crate::domain::containers::stations::data_slots(&open.menu)
    }

    /// Manda todo el menú (`sendAllDataToRemote`).
    fn send_full_menu(&mut self) -> Result<(), SessionError> {
        let slots = self.current_menu_slots();
        let state_id = self.next_inventory_state();
        let carried = self.inventory.carried();
        let container_id = self.current_menu_id();
        self.send_progression(crate::domain::progression_packets::ProgressionPacket::ContainerContent {
            container_id,
            state_id,
            slots: slots.clone(),
            carried,
        })?;
        self.phase6.remote = slots;
        self.phase6.remote_carried = carried;
        let data = self.current_menu_data();
        for (property, value) in data.iter().enumerate() {
            self.send_progression(crate::domain::progression_packets::ProgressionPacket::ContainerData {
                container_id,
                property: property as i16,
                value: *value as i16,
            })?;
        }
        self.phase6.remote_data = data;
        Ok(())
    }

    /// Manda solo lo que cambió (`broadcastChanges`).
    fn sync_menu(&mut self) -> Result<(), SessionError> {
        let slots = self.current_menu_slots();
        let container_id = self.current_menu_id();
        if self.phase6.remote.len() != slots.len() {
            return self.send_full_menu();
        }
        let changed: Vec<usize> = (0..slots.len())
            .filter(|slot| slots[*slot] != self.phase6.remote[*slot])
            .collect();
        if !changed.is_empty() {
            let state_id = self.next_inventory_state();
            for slot in changed {
                self.send_progression(crate::domain::progression_packets::ProgressionPacket::ContainerSlot {
                    container_id,
                    state_id,
                    slot: slot as i16,
                    item: slots[slot],
                })?;
            }
            self.phase6.remote = slots;
        }
        let carried = self.inventory.carried();
        if carried != self.phase6.remote_carried {
            self.send(&ClientboundPacket::SetCursorItem { item: carried })?;
            self.phase6.remote_carried = carried;
        }
        let data = self.current_menu_data();
        for (property, value) in data.iter().enumerate() {
            if self.phase6.remote_data.get(property) != Some(value) {
                self.send_progression(crate::domain::progression_packets::ProgressionPacket::ContainerData {
                    container_id,
                    property: property as i16,
                    value: *value as i16,
                })?;
            }
        }
        self.phase6.remote_data = data;
        Ok(())
    }

    /// `ContainerClick` de cualquier menú.
    fn click_container(
        &mut self,
        container_id: i32,
        state_id: i32,
        slot: i16,
        button: i8,
        click_type: i32,
    ) -> Result<(), SessionError> {
        if self.dead || container_id != self.current_menu_id() {
            return Ok(());
        }
        let input = ContainerInput::from_id(click_type);
        let env = self.menu_env();
        let equipment_before = self.equipment_snapshot();
        // Lo que el cliente tiene: ya se le mandó todo lo cambiado por otras vías.
        self.phase6.remote = self.current_menu_slots();
        self.phase6.remote_carried = self.inventory.carried();
        let outcome = match self.phase6.menu.take() {
            Some(mut open) => {
                self.load_menu_container(&mut open);
                let outcome = open.menu.click(&env, &mut self.inventory, slot, button, input);
                self.store_menu_container(&open);
                self.phase6.menu = Some(open);
                outcome
            }
            None => self.phase6.player_menu.click(&env, &mut self.inventory, slot, button, input),
        };
        self.using_item = None;
        if state_id != self.inventory_state {
            self.send_full_menu()?;
        } else {
            self.sync_menu()?;
        }
        if let Some(position) = self.feet_block() {
            for stack in &outcome.dropped {
                self.spawn_drop(position, *stack)?;
            }
        }
        self.apply_menu_events(&outcome.events)?;
        if self.equipment_snapshot() != equipment_before {
            self.sync_equipment()?;
        }
        Ok(())
    }

    fn equipment_snapshot(&self) -> [ItemStack; 6] {
        [
            self.inventory.held(),
            self.inventory.offhand(),
            self.inventory.armor(0),
            self.inventory.armor(1),
            self.inventory.armor(2),
            self.inventory.armor(3),
        ]
    }

    /// Botones de las mesas: fila de la mesa de encantamientos o receta del cortapiedras.
    fn click_container_button(&mut self, container_id: i32, button: i32) -> Result<(), SessionError> {
        if self.dead || container_id != self.current_menu_id() {
            return Ok(());
        }
        let env = self.menu_env();
        let Some(mut open) = self.phase6.menu.take() else {
            return Ok(());
        };
        let mut outcome = crate::domain::containers::menu::MenuOutcome::default();
        let done = match open.menu.kind {
            MenuKind::Enchantment => {
                crate::domain::containers::stations::enchant(&mut open.menu, &env, button, &mut outcome)
            }
            MenuKind::Stonecutter => crate::domain::containers::stations::select_stonecutter(&mut open.menu, button),
            _ => false,
        };
        if done {
            open.menu.refresh(&env, &mut self.inventory);
        }
        self.phase6.menu = Some(open);
        self.apply_menu_events(&outcome.events)?;
        if done {
            // La semilla nueva cambia las tres filas de la mesa.
            if let Some(open) = self.phase6.menu.as_mut() {
                open.menu.station.enchant_seed = self.phase6.extras.enchant_seed;
                let env = crate::domain::containers::menu::MenuEnv {
                    xp_level: self.phase6.extras.experience.level,
                    ..env
                };
                open.menu.refresh(&env, &mut self.inventory);
            }
        }
        self.sync_menu()
    }

    /// Nombre del yunque (`RenameItem`).
    fn rename_in_anvil(&mut self, name: String) -> Result<(), SessionError> {
        let env = self.menu_env();
        let Some(open) = self.phase6.menu.as_mut() else {
            return Ok(());
        };
        if open.menu.kind != MenuKind::Anvil {
            return Ok(());
        }
        // `AnvilMenu.MAX_NAME_LENGTH` = 50, y sin caracteres de control.
        let clean: String = name.chars().filter(|ch| !ch.is_control()).take(50).collect();
        open.menu.station.anvil_name = Some(clean);
        open.menu.refresh(&env, &mut self.inventory);
        self.sync_menu()
    }

    /// Abre un menú (`openMenu`): cierra el anterior y manda `OpenScreen` y su contenido.
    fn open_menu(&mut self, kind: MenuKind, source: MenuSource, title: &str) -> Result<(), SessionError> {
        self.close_open_menu(true)?;
        self.phase6.counter = self.phase6.counter % 100 + 1;
        let mut open = OpenMenu {
            menu: crate::domain::containers::menu::Menu::new(kind, self.phase6.counter),
            source,
        };
        open.menu.station.enchant_seed = self.phase6.extras.enchant_seed;
        if let MenuSource::Station(position) = open.source {
            if kind == MenuKind::Enchantment {
                open.menu.station.bookcases = self.count_bookshelves(position);
            }
        }
        self.load_menu_container(&mut open);
        let env = self.menu_env();
        open.menu.refresh(&env, &mut self.inventory);
        let Some(menu_type) = kind.menu_type() else {
            return Ok(());
        };
        self.send_progression(crate::domain::progression_packets::ProgressionPacket::OpenScreen {
            container_id: open.menu.container_id,
            menu_type,
            title: title.to_owned(),
        })?;
        let viewers_at = match &open.source {
            MenuSource::Blocks(positions) => positions.clone(),
            MenuSource::EnderChest(position) => vec![*position],
            MenuSource::Station(_) => Vec::new(),
        };
        self.phase6.menu = Some(open);
        self.send_full_menu()?;
        for position in viewers_at {
            self.change_viewers(position, 1)?;
        }
        Ok(())
    }

    /// Suma o resta un espectador y mueve la tapa (`BlockEvent` 1 con el número).
    fn change_viewers(&mut self, position: BlockCoord, delta: i32) -> Result<(), SessionError> {
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let state = self.block_state(position);
        let name = gameplay.blocks.block_name(state).unwrap_or("");
        let viewers = {
            let mut entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
            match entities.get_mut(position) {
                Some(entity) => {
                    entity.viewers = (entity.viewers + delta).max(0);
                    entity.viewers
                }
                // El cofre de ender no tiene entidad propia aquí: cuenta solo este jugador.
                None => (delta > 0) as i32,
            }
        };
        let lidded = name == "chest" || name == "trapped_chest" || name == "ender_chest" || name.ends_with("shulker_box");
        if lidded {
            if let Some(block) = gameplay.blocks.block_id(name) {
                self.broadcast_progression(crate::domain::progression_packets::ProgressionPacket::BlockEvent {
                    position,
                    action: 1,
                    param: viewers.clamp(0, 255) as u8,
                    block,
                })?;
            }
        }
        if name == "barrel" {
            let open = if viewers > 0 { "true" } else { "false" };
            if let Some(next) = gameplay.blocks.with_property(state, "open", open) {
                if next != state {
                    self.change_block(position, next)?;
                }
            }
        }
        Ok(())
    }

    /// Cierra el menú abierto. Las mesas devuelven lo que quede al inventario.
    /// `tell_client`: el servidor cierra y avisa (`ContainerClose`).
    fn close_open_menu(&mut self, tell_client: bool) -> Result<(), SessionError> {
        let Some(mut open) = self.phase6.menu.take() else {
            return Ok(());
        };
        self.load_menu_container(&mut open);
        let mut leftovers = open.menu.take_leftovers(&mut self.inventory);
        self.store_menu_container(&open);
        let carried = self.inventory.carried();
        if !carried.is_empty() {
            leftovers.push(carried);
            self.inventory.set_carried(ItemStack::empty());
        }
        if tell_client {
            self.send_progression(crate::domain::progression_packets::ProgressionPacket::ContainerClose {
                container_id: open.menu.container_id,
            })?;
        }
        self.return_to_player(leftovers)?;
        match &open.source {
            MenuSource::Blocks(positions) => {
                for position in positions.clone() {
                    self.change_viewers(position, -1)?;
                }
            }
            MenuSource::EnderChest(position) => self.change_viewers(*position, -1)?,
            MenuSource::Station(_) => {}
        }
        self.phase6.remote.clear();
        Ok(())
    }

    /// `ContainerClose` del cliente. El 0 es su inventario: la rejilla 2×2 vuelve.
    fn close_container(&mut self, container_id: i32) -> Result<(), SessionError> {
        if container_id == 0 {
            let env = self.menu_env();
            let mut leftovers = self.phase6.player_menu.take_leftovers(&mut self.inventory);
            let carried = self.inventory.carried();
            if !carried.is_empty() {
                leftovers.push(carried);
                self.inventory.set_carried(ItemStack::empty());
            }
            self.phase6.player_menu.refresh(&env, &mut self.inventory);
            let changed = !leftovers.is_empty();
            self.return_to_player(leftovers)?;
            if changed {
                self.send_inventory()?;
            }
            return Ok(());
        }
        if container_id == self.current_menu_id() {
            self.close_open_menu(false)?;
            self.send_inventory()?;
        }
        Ok(())
    }

    /// Mete pilas en el inventario; lo que no cabe cae a los pies.
    fn return_to_player(&mut self, stacks: Vec<ItemStack>) -> Result<(), SessionError> {
        for stack in stacks {
            if !self.give_item(stack)? {
                if let Some(position) = self.feet_block() {
                    self.spawn_drop(position, stack)?;
                }
            }
        }
        Ok(())
    }

    /// `EnchantingTableBlock.BOOKSHELF_OFFSETS`: estanterías a dos bloques con aire entre medias.
    fn count_bookshelves(&self, table: BlockCoord) -> i32 {
        let mut count = 0;
        for dx in -2i32..=2 {
            for dz in -2i32..=2 {
                if dx.abs() != 2 && dz.abs() != 2 {
                    continue;
                }
                for dy in 0..=1 {
                    let shelf = table.offset((dx, dy, dz));
                    let between = table.offset((dx / 2, dy, dz / 2));
                    if self.block_name(self.block_state(shelf)) == Some("bookshelf")
                        && self.block_state(between) == BLOCK_STATE_AIR
                    {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Pulsar un bloque con uso de la fase 6. Devuelve si lo gestionó (y no hay que colocar).
    /// Los datos de la fase 6 para las entidades de bloque (cofres, hornos...). Su
    /// almacén (`block-entities.txt`) es uno solo y sin dimensión, así que de momento
    /// solo vale en el overworld: en el Nether y el End un cofre es un bloque sin
    /// inventario (no se abre ni guarda nada) para no mezclar posiciones de dos mundos.
    fn block_entity_gameplay(&self) -> Option<&'a crate::application::gameplay::Gameplay> {
        self.gameplay.filter(|_| self.dimension == Dimension::Overworld)
    }

    fn use_container_block(&mut self, position: BlockCoord, state: i32) -> Result<bool, SessionError> {
        let Some(gameplay) = self.block_entity_gameplay() else {
            return Ok(false);
        };
        let Some(name) = gameplay.blocks.block_name(state) else {
            return Ok(false);
        };
        let station = |kind: MenuKind| Some((kind, MenuSource::Station(position)));
        let opened = match name {
            "crafting_table" => station(MenuKind::Crafting),
            "anvil" | "chipped_anvil" | "damaged_anvil" => station(MenuKind::Anvil),
            "grindstone" => station(MenuKind::Grindstone),
            "smithing_table" => station(MenuKind::Smithing),
            "stonecutter" => station(MenuKind::Stonecutter),
            "enchanting_table" => station(MenuKind::Enchantment),
            "loom" => station(MenuKind::Loom),
            "cartography_table" => station(MenuKind::Cartography),
            "ender_chest" => Some((MenuKind::Generic { rows: 3 }, MenuSource::EnderChest(position))),
            "composter" => {
                self.use_composter(position, state)?;
                return Ok(true);
            }
            _ => None,
        };
        if let Some((kind, source)) = opened {
            let title = match (name, kind) {
                ("ender_chest", _) => "container.enderchest",
                (_, kind) => kind.default_title(),
            };
            self.open_menu(kind, source, title)?;
            self.note_interaction(name)?;
            return Ok(true);
        }
        let Some(container) = crate::domain::containers::block_entities::ContainerBlock::for_block(name) else {
            return Ok(false);
        };
        use crate::domain::containers::block_entities::ContainerBlock;
        let mut positions = vec![position];
        let mut kind = match container {
            ContainerBlock::Chest | ContainerBlock::TrappedChest | ContainerBlock::Barrel => MenuKind::Generic { rows: 3 },
            ContainerBlock::ShulkerBox => MenuKind::ShulkerBox,
            ContainerBlock::Furnace(cooking) => MenuKind::Furnace(cooking),
            ContainerBlock::Hopper => MenuKind::Hopper,
            ContainerBlock::Dispenser | ContainerBlock::Dropper => MenuKind::Generic3x3,
            ContainerBlock::Brewing => MenuKind::Brewing,
        };
        // Cofre doble: la otra mitad, si encaja (`ChestBlock.getConnectedDirection`).
        if matches!(container, ContainerBlock::Chest | ContainerBlock::TrappedChest) {
            let chest_type = gameplay.blocks.property(state, "type").unwrap_or("single");
            let facing = gameplay.blocks.property(state, "facing").unwrap_or("north");
            let side = match chest_type {
                "left" => Some(clockwise(facing)),
                "right" => Some(counter_clockwise(facing)),
                _ => None,
            };
            if let Some(offset) = side.and_then(horizontal_offset) {
                let partner = position.offset(offset);
                let partner_state = self.block_state(partner);
                if gameplay.blocks.block_name(partner_state) == Some(name) {
                    // `DoubleBlockCombiner`: la mitad derecha es la de arriba del menú.
                    positions = if chest_type == "right" {
                        vec![position, partner]
                    } else {
                        vec![partner, position]
                    };
                    kind = MenuKind::Generic { rows: 6 };
                }
            }
        }
        {
            let mut entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
            for at in &positions {
                let entity = entities.get_or_create(*at, container);
                // Botín de estructura sin abrir: se tira ahora (`unpackLootTable`).
                if let Some((table, seed)) = entity.loot_table.take() {
                    if let Some(items) = gameplay
                        .chest_loot
                        .as_ref()
                        .and_then(|loot| loot.fill(&table, seed, entity.items.len()))
                    {
                        for (slot, stack) in items.into_iter().enumerate() {
                            if slot < entity.items.len() {
                                entity.items[slot] = stack;
                            }
                        }
                    }
                }
            }
        }
        let title = match name {
            "barrel" => "container.barrel",
            "dropper" => "container.dropper",
            _ => kind.default_title(),
        };
        self.open_menu(kind, MenuSource::Blocks(positions), title)?;
        self.note_interaction(name)?;
        Ok(true)
    }

    /// `ComposterBlock.useItemOn` / `useWithoutItem`.
    fn use_composter(&mut self, position: BlockCoord, state: i32) -> Result<(), SessionError> {
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let level: i32 = gameplay
            .blocks
            .property(state, "level")
            .and_then(|level| level.parse().ok())
            .unwrap_or(0);
        if level == 8 {
            // Lleno: suelta polvo de hueso y vuelve a 0.
            if let Some(empty) = gameplay.blocks.with_property(state, "level", "0") {
                self.change_block(position, empty)?;
            }
            if let Some(bone_meal) = mc_registry::domain::item_registry::item_id("bone_meal") {
                self.spawn_drop(position.offset((0, 1, 0)), ItemStack::one(bone_meal))?;
            }
            return Ok(());
        }
        let held = self.inventory.held();
        let chance = held.properties().compost;
        if level >= 7 || held.is_empty() || chance <= 0 {
            return self.resend_block(position);
        }
        // Un compostador vacío siempre sube con el primer objeto.
        let roll = self.phase6.next_float() * 100.0;
        if level == 0 || roll < chance as f32 {
            let next = (level + 1).to_string();
            if let Some(grown) = gameplay.blocks.with_property(state, "level", &next) {
                self.change_block(position, grown)?;
            }
            if level + 1 == 7 {
                gameplay
                    .composting
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((position, 20));
            }
        }
        if !self.creative {
            self.consume_held()?;
        }
        Ok(())
    }

    /// Al colocar: cofres que se juntan en dobles (`ChestBlock.getStateForPlacement`).
    fn adjust_placement(&mut self, target: BlockCoord, state: i32) -> Result<i32, SessionError> {
        let Some(gameplay) = self.block_entity_gameplay() else {
            return Ok(state);
        };
        let Some(name) = gameplay.blocks.block_name(state) else {
            return Ok(state);
        };
        if name != "chest" && name != "trapped_chest" {
            return Ok(state);
        }
        let facing = gameplay.blocks.property(state, "facing").unwrap_or("north").to_owned();
        for (side, own_type, partner_type) in [
            (clockwise(&facing), "left", "right"),
            (counter_clockwise(&facing), "right", "left"),
        ] {
            let Some(offset) = horizontal_offset(side) else {
                continue;
            };
            let partner = target.offset(offset);
            let partner_state = self.block_state(partner);
            if gameplay.blocks.block_name(partner_state) == Some(name)
                && gameplay.blocks.property(partner_state, "type") == Some("single")
                && gameplay.blocks.property(partner_state, "facing") == Some(facing.as_str())
            {
                if let (Some(own), Some(other)) = (
                    gameplay.blocks.with_property(state, "type", own_type),
                    gameplay.blocks.with_property(partner_state, "type", partner_type),
                ) {
                    self.change_block(partner, other)?;
                    return Ok(own);
                }
            }
        }
        Ok(state)
    }

    /// Tras colocar: la entidad de bloque, con el contenido de la caja de shulker.
    fn on_block_placed(&mut self, target: BlockCoord, state: i32, held: ItemStack) -> Result<(), SessionError> {
        let Some(gameplay) = self.block_entity_gameplay() else {
            return Ok(());
        };
        let name = gameplay.blocks.block_name(state).unwrap_or("");
        if let Some(container) = crate::domain::containers::block_entities::ContainerBlock::for_block(name) {
            let mut entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
            let entity = entities.get_or_create(target, container);
            entity.items.iter_mut().for_each(|slot| *slot = ItemStack::empty());
            for (slot, stack) in held.container().into_iter().enumerate() {
                if slot < entity.items.len() {
                    entity.items[slot] = stack;
                }
            }
        }
        self.note_used(held.item_id);
        self.progress_event(&mc_progress::domain::ProgressEvent::PlacedBlock {
            block: &format!("minecraft:{name}"),
        })
    }

    /// Al romper: el contenido del contenedor cae y la caja de shulker se lleva el suyo.
    /// Devuelve el botín ya ajustado.
    fn on_block_broken(&mut self, position: BlockCoord, state: i32, mut drops: Vec<ItemStack>) -> Vec<ItemStack> {
        let Some(gameplay) = self.block_entity_gameplay() else {
            return drops;
        };
        let name = gameplay.blocks.block_name(state).unwrap_or("");
        if let Some(block) = gameplay.blocks.block_id(name) {
            self.phase6
                .extras
                .progress
                .stats
                .add((mc_progress::domain::StatType::Mined, block), 1);
            self.phase6.dirty = true;
        }
        let removed = gameplay
            .block_entities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(position);
        let Some(entity) = removed else {
            return drops;
        };
        if name.ends_with("shulker_box") {
            // `copy_components` de su tabla: el objeto se lleva el contenido. En creativo
            // vanilla también lo suelta si no está vacía.
            let item = mc_registry::domain::item_registry::item_id(name);
            let mut found = false;
            for stack in drops.iter_mut() {
                if Some(stack.item_id) == item {
                    *stack = stack.with_container(entity.items.clone());
                    found = true;
                }
            }
            if !found && !entity.is_empty() {
                if let Some(item) = item {
                    drops.push(ItemStack::one(item).with_container(entity.items.clone()));
                }
            }
            return drops;
        }
        drops.extend(entity.items.into_iter().filter(|stack| !stack.is_empty()));
        drops
    }

    /// Mantiene el menú al día (cambios de otros jugadores, tolvas, hornos) y lo
    /// cierra si el bloque desaparece o el jugador se aleja.
    fn tick_menu(&mut self) -> Result<(), SessionError> {
        let Some(mut open) = self.phase6.menu.take() else {
            return Ok(());
        };
        let anchor = match &open.source {
            MenuSource::Blocks(positions) => positions[0],
            MenuSource::EnderChest(position) | MenuSource::Station(position) => *position,
        };
        let still_there = match &open.source {
            MenuSource::Blocks(positions) => self.gameplay.is_some_and(|gameplay| {
                let entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
                positions.iter().all(|position| entities.get(*position).is_some())
            }),
            _ => self.block_state(anchor) != BLOCK_STATE_AIR,
        };
        let near = self.feet().is_some_and(|(x, y, z)| {
            let dx = x - (f64::from(anchor.x) + 0.5);
            let dy = y + 1.0 - (f64::from(anchor.y) + 0.5);
            let dz = z - (f64::from(anchor.z) + 0.5);
            dx * dx + dy * dy + dz * dz <= MENU_REACH_SQUARED
        });
        self.load_menu_container(&mut open);
        self.phase6.menu = Some(open);
        if !still_there || !near {
            self.close_open_menu(true)?;
            return self.send_inventory();
        }
        self.sync_menu()
    }

    /// Lo que pasó en el menú: estadísticas, experiencia, logros, el yunque que se gasta.
    fn apply_menu_events(
        &mut self,
        events: &[crate::domain::containers::menu::MenuEvent],
    ) -> Result<(), SessionError> {
        use crate::domain::containers::menu::MenuEvent;
        for event in events {
            match event {
                MenuEvent::Crafted { item_id, count, recipe } => {
                    self.phase6
                        .extras
                        .progress
                        .stats
                        .add((mc_progress::domain::StatType::Crafted, *item_id), *count);
                    self.phase6.dirty = true;
                    if let Some(id) = recipe.and_then(|index| {
                        self.gameplay
                            .and_then(|gameplay| gameplay.recipes.entries.get(index))
                            .map(|entry| entry.id.clone())
                    }) {
                        self.progress_event(&mc_progress::domain::ProgressEvent::RecipeCrafted {
                            recipe: &id,
                            ingredients: &[],
                        })?;
                        // `awardUsedRecipes`: lo fabricado entra en el libro.
                        self.unlock_recipes(&[id])?;
                    }
                }
                MenuEvent::Smelted { item_id, count } => {
                    self.phase6
                        .extras
                        .progress
                        .stats
                        .add((mc_progress::domain::StatType::Crafted, *item_id), *count);
                    self.phase6.dirty = true;
                    let stored = self.take_furnace_xp();
                    let roll = self.phase6.next_float();
                    let points = crate::domain::containers::experience::furnace_experience(1, stored, roll);
                    self.award_experience(points)?;
                }
                MenuEvent::SpendLevels(levels) => {
                    self.phase6.extras.experience.spend_levels(*levels);
                    self.phase6.dirty = true;
                    self.send_experience()?;
                }
                MenuEvent::Experience(points) => self.award_experience(*points)?,
                MenuEvent::Enchanted { item_id, levels } => {
                    // `onEnchantmentPerformed`: semilla nueva para la próxima vez.
                    self.phase6.extras.enchant_seed = self.phase6.next_random() as i32;
                    self.phase6.extras.progress.stats.add_custom("enchant_item", 1);
                    self.phase6.dirty = true;
                    self.progress_event(&mc_progress::domain::ProgressEvent::EnchantedItem {
                        item: *item_id,
                        levels: *levels,
                    })?;
                }
                MenuEvent::AnvilUsed => self.wear_anvil()?,
            }
        }
        Ok(())
    }

    /// La experiencia guardada del horno abierto (se vacía al sacar el resultado).
    fn take_furnace_xp(&mut self) -> f32 {
        let (Some(gameplay), Some(open)) = (self.gameplay, self.phase6.menu.as_ref()) else {
            return 0.0;
        };
        let MenuSource::Blocks(positions) = &open.source else {
            return 0.0;
        };
        let mut entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
        positions
            .first()
            .and_then(|position| entities.get_mut(*position))
            .map(|entity| std::mem::take(&mut entity.furnace.stored_xp))
            .unwrap_or(0.0)
    }

    /// `AnvilMenu.onTake`: un 12 % de las veces el yunque se estropea un grado.
    fn wear_anvil(&mut self) -> Result<(), SessionError> {
        if self.creative {
            return Ok(());
        }
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let Some(MenuSource::Station(position)) = self.phase6.menu.as_ref().map(|open| open.source.clone()) else {
            return Ok(());
        };
        if self.phase6.next_float() >= 0.12 {
            return Ok(());
        }
        let state = self.block_state(position);
        let next_name = match gameplay.blocks.block_name(state) {
            Some("anvil") => "chipped_anvil",
            Some("chipped_anvil") => "damaged_anvil",
            _ => {
                self.change_block(position, BLOCK_STATE_AIR)?;
                return self.close_open_menu(true);
            }
        };
        let facing = gameplay.blocks.property(state, "facing").unwrap_or("north").to_owned();
        if let Some(next) = gameplay
            .blocks
            .default_state(next_name)
            .and_then(|default| gameplay.blocks.with_property(default, "facing", &facing))
        {
            self.change_block(position, next)?;
        }
        Ok(())
    }

    /// Experiencia ganada (horno, piedra de afilar, recompensas).
    fn award_experience(&mut self, points: i32) -> Result<(), SessionError> {
        if points <= 0 {
            return Ok(());
        }
        self.phase6.extras.experience.add_points(points);
        self.phase6.dirty = true;
        self.send_experience()
    }

    fn send_experience(&mut self) -> Result<(), SessionError> {
        let xp = self.phase6.extras.experience;
        // Para `/xp query`, que no puede preguntarle a la sesión.
        let points = experience_points(&xp);
        if let Some(hub) = self.hub {
            hub.update_player(self.entity_id, |info| {
                info.xp_level = xp.level;
                info.xp_points = points;
            });
        }
        self.send_progression(crate::domain::progression_packets::ProgressionPacket::SetExperience {
            progress: xp.progress.clamp(0.0, 1.0),
            level: xp.level,
            total: xp.total,
        })
    }

    /// Nivel de experiencia del jugador (para quien lo necesite: comandos, combate).
    #[allow(dead_code)]
    fn experience_level(&self) -> i32 {
        self.phase6.extras.experience.level
    }
}
