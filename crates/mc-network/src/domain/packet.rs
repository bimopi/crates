use super::{
    BlockCoord, ClientIntent, ItemStack, KnownPack, NetworkTagRegistry, PlayerProfile,
    ServerStatus, Uuid,
};
use super::light::ChunkLight;
use super::server_packets::{ServerPacket, ServerboundServerPacket};

/// La luz de un chunk se compara por sus bytes: lo necesitan los paquetes para
/// poder compararse entre sí.
impl PartialEq for ChunkLight {
    fn eq(&self, other: &Self) -> bool {
        self.sky == other.sky && self.block == other.block
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerboundPacket {
    Intention {
        protocol_version: i32,
        host_name: String,
        port: u16,
        intent: ClientIntent,
    },
    StatusRequest,
    PingRequest {
        time: i64,
    },
    LoginHello {
        name: String,
        profile_id: Uuid,
    },
    LoginAcknowledged,
    ConfigSelectKnownPacks {
        packs: Vec<KnownPack>,
    },
    ConfigFinish,
    PlayerAction {
        action: i32,
        position: BlockCoord,
        sequence: i32,
    },
    UseItemOn {
        position: BlockCoord,
        direction: i32,
        hit_y: f32,
        sequence: i32,
    },
    AcceptTeleportation {
        id: i32,
    },
    ClientInformation {
        view_distance: i32,
    },
    /// Golpes, interacción con entidades, balanceo del brazo y correr (`domain::combat`).
    Combat(super::combat::packets::CombatAction),
    /// Usar el objeto de una mano. `yaw` y `pitch` son la mirada del cliente, en grados.
    UseItem {
        hand: i32,
        yaw: f32,
        pitch: f32,
        /// Número de predicción del cliente: hay que confirmarlo con `BlockChangedAck`.
        sequence: i32,
    },
    Chat {
        message: String,
    },
    ChatCommand {
        command: String,
    },
    PlayerAbilities {
        flying: bool,
    },
    MovePlayer {
        position: Option<(f64, f64, f64)>,
        rotation: Option<(f32, f32)>,
        on_ground: bool,
    },
    SetCarriedItem {
        slot: i16,
    },
    SetCreativeSlot {
        slot: i16,
        item: ItemStack,
    },
    ContainerClick {
        container_id: i32,
        state_id: i32,
        slot: i16,
        button: i8,
        click_type: i32,
    },
    ContainerButtonClick {
        container_id: i32,
        button_id: i32,
    },
    ContainerClose {
        container_id: i32,
    },
    /// Respuesta del cliente al keepalive del servidor.
    KeepAlive {
        id: i64,
    },
    ClientCommand {
        action: i32,
    },
    /// Paquetes del servidor multijugador: autocompletado, canales de plugin, ritmo de chunks...
    Server(ServerboundServerPacket),
    /// Contenedores, libro de recetas y logros (fase 6).
    Progression(super::progression_packets::ProgressionServerbound),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerInfoEntry {
    pub uuid: Uuid,
    pub name: String,
    pub game_mode: i32,
}

// `Server` lleva textos con estilo: es la variante grande, pero los paquetes se
// codifican al momento y no se guardan en masa, así que no compensa meterla en una caja.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum ClientboundPacket {
    /// Golpes, criaturas, experiencia, efectos, sonidos y partículas (`domain::combat`).
    Combat(super::combat::packets::CombatPacket),
    StatusResponse(ServerStatus),
    PongResponse {
        time: i64,
    },
    LoginDisconnect {
        reason: String,
    },
    LoginCompression {
        threshold: i32,
    },
    LoginFinished {
        profile: PlayerProfile,
        session_id: Uuid,
    },
    EnabledFeatures {
        features: Vec<String>,
    },
    SelectKnownPacks {
        packs: Vec<KnownPack>,
    },
    RegistryData {
        registry: String,
        entry_ids: Vec<String>,
    },
    UpdateTags {
        registries: Vec<NetworkTagRegistry>,
    },
    FinishConfiguration,
    ConfigurationDisconnect {
        reason: String,
    },
    PlayDisconnect {
        reason: String,
    },
    PlayLogin {
        entity_id: i32,
        dimension_type_id: i32,
        view_radius: i32,
        /// El nivel en el que entra el jugador.
        dimension: super::dimensions::Dimension,
    },
    /// Cambio de dimensión o reaparición (`ClientboundRespawnPacket`).
    Respawn {
        dimension_type_id: i32,
        dimension: super::dimensions::Dimension,
        game_mode: i32,
        /// Qué conserva el cliente: 1 atributos, 2 datos de entidad, 3 todo.
        data_to_keep: u8,
    },
    GameEvent {
        event: u8,
        param: f32,
    },
    ChunkBatchStart,
    ChunkBatchFinished {
        batch_size: i32,
    },
    LevelChunkWithLight {
        x: i32,
        z: i32,
        /// Id de registro del bioma de cada celda de 4×4 horizontal (16 celdas).
        biomes: [i32; 16],
        block_states: Vec<i32>,
        light: ChunkLight,
    },
    LightUpdate {
        x: i32,
        z: i32,
        light: ChunkLight,
    },
    SetChunkCacheCenter {
        x: i32,
        z: i32,
    },
    ForgetLevelChunk {
        x: i32,
        z: i32,
    },
    PlayerPosition {
        teleport_id: i32,
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
    },
    KeepAlive {
        id: i64,
    },
    BlockUpdate {
        position: BlockCoord,
        state: i32,
    },
    BlockChangedAck {
        sequence: i32,
    },
    SystemChat {
        text: String,
    },
    Abilities {
        invulnerable: bool,
        flying: bool,
        can_fly: bool,
        instabuild: bool,
    },
    PlayerInfoAdd {
        entries: Vec<PlayerInfoEntry>,
    },
    PlayerInfoRemove {
        uuids: Vec<Uuid>,
    },
    AddPlayerEntity {
        entity_id: i32,
        uuid: Uuid,
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
    },
    RemoveEntities {
        ids: Vec<i32>,
    },
    TeleportEntity {
        entity_id: i32,
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
    },
    MoveEntityPos {
        entity_id: i32,
        delta: (i16, i16, i16),
        on_ground: bool,
    },
    MoveEntityPosRot {
        entity_id: i32,
        delta: (i16, i16, i16),
        yaw: f32,
        pitch: f32,
        on_ground: bool,
    },
    MoveEntityRot {
        entity_id: i32,
        yaw: f32,
        pitch: f32,
        on_ground: bool,
    },
    RotateHead {
        entity_id: i32,
        yaw: f32,
    },
    SyncEntityPosition {
        entity_id: i32,
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
        on_ground: bool,
    },
    SetEquipment {
        entity_id: i32,
        slots: Vec<(u8, ItemStack)>,
    },
    ChangeDifficulty {
        level: i32,
        locked: bool,
    },
    SetTime {
        total_ticks: i64,
    },
    SetContainerContent {
        state_id: i32,
        slots: Vec<ItemStack>,
    },
    SetContainerSlot {
        state_id: i32,
        slot: i16,
        item: ItemStack,
    },
    SetHeldSlot {
        slot: i32,
    },
    SetChunkCacheRadius {
        radius: i32,
    },
    /// `ClientboundSetSimulationDistancePacket`: radio de chunks que el servidor simula.
    SetSimulationDistance {
        distance: i32,
    },
    /// `ClientboundInitializeBorderPacket`: el borde del mundo, quieto (sin cambio de
    /// tamaño en curso: el tamaño viejo y el nuevo son el mismo).
    InitializeBorder {
        center_x: f64,
        center_z: f64,
        size: f64,
        absolute_max_size: i32,
        warning_blocks: i32,
        warning_time: i32,
    },
    SetCursorItem {
        item: ItemStack,
    },
    SetPlayerInventory {
        slot: i32,
        item: ItemStack,
    },
    SetHealth {
        health: f32,
        food: i32,
        saturation: f32,
    },
    AddEntity {
        entity_id: i32,
        uuid: Uuid,
        entity_type: i32,
        x: f64,
        y: f64,
        z: f64,
        /// Datos del tipo de entidad: el estado del bloque para un bloque que cae, 0 si no.
        data: i32,
    },
    SetItemEntity {
        entity_id: i32,
        item: ItemStack,
    },
    TakeItem {
        item_id: i32,
        player_id: i32,
        amount: i32,
    },
    /// Paquetes del servidor multijugador: comandos, chat, lista, marcadores, títulos...
    Server(ServerPacket),
    /// Contenedores, experiencia, estadísticas, logros y libro de recetas (fase 6).
    Progression(super::progression_packets::ProgressionPacket),
}
