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
                    if let Some(entity) = entities.get(self.dimension, *position) {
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
                    if let Some(entity) = entities.get_mut(self.dimension, *position) {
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
            if let Some(entity) = positions.first().and_then(|position| entities.get(self.dimension, *position)) {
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
        self.stop_using()?;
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
}
include!("containers/change_viewers_to_use_composter.rs");
include!("containers/adjust_placement_to_experience_level.rs");
