//! Paquetes del servidor multijugador (fases 7 y 9): comandos, chat, lista de
//! jugadores, títulos, barras de jefe, marcadores, equipos, cambios de bloque por
//! sección y canales de plugin. Van en su propio enum para que `ClientboundPacket` y
//! `ServerboundPacket` solo ganen una variante cada uno.

use mc_commands::domain::text::Text;

use super::Uuid;

/// Una entrada de `ClientboundPlayerInfoUpdatePacket`. Solo se escriben los campos de
/// las acciones pedidas.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerInfoUpdate {
    pub uuid: Uuid,
    pub name: String,
    pub game_mode: i32,
    pub listed: bool,
    pub latency: i32,
    pub display_name: Option<Text>,
}

/// Bits de `ClientboundPlayerInfoUpdatePacket.Action`.
pub mod info_actions {
    pub const ADD_PLAYER: u8 = 1 << 0;
    pub const INITIALIZE_CHAT: u8 = 1 << 1;
    pub const UPDATE_GAME_MODE: u8 = 1 << 2;
    pub const UPDATE_LISTED: u8 = 1 << 3;
    pub const UPDATE_LATENCY: u8 = 1 << 4;
    pub const UPDATE_DISPLAY_NAME: u8 = 1 << 5;
}

/// Operaciones de `ClientboundBossEventPacket`, en orden de id.
#[derive(Debug, Clone, PartialEq)]
pub enum BossEventOperation {
    Add {
        name: Text,
        progress: f32,
        color: i32,
        overlay: i32,
        flags: u8,
    },
    Remove,
    UpdateProgress(f32),
    UpdateName(Text),
    UpdateStyle {
        color: i32,
        overlay: i32,
    },
    UpdateProperties(u8),
}

/// Parámetros de equipo de `ClientboundSetPlayerTeamPacket`.
#[derive(Debug, Clone, PartialEq)]
pub struct TeamParameters {
    pub display_name: Text,
    pub prefix: Text,
    pub suffix: Text,
    pub name_tag_visibility: i32,
    pub collision_rule: i32,
    /// Id de `TeamColor`; `None` es `reset`.
    pub color: Option<i32>,
    pub options: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TeamAction {
    Add {
        parameters: TeamParameters,
        players: Vec<String>,
    },
    Remove,
    Change(TeamParameters),
    Join(Vec<String>),
    Leave(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerPacket {
    /// Árbol de comandos ya serializado por `mc-commands` (sin el id).
    Commands {
        body: Vec<u8>,
    },
    CommandSuggestions {
        id: i32,
        start: i32,
        length: i32,
        matches: Vec<String>,
    },
    /// Mensaje de sistema con formato; `overlay` lo pone sobre la barra rápida.
    SystemMessage {
        message: Text,
        overlay: bool,
    },
    /// Chat de un jugador sin firma (`ClientboundDisguisedChatPacket`): el cliente lo
    /// trata como chat de jugador, separado de los mensajes de sistema.
    DisguisedChat {
        message: Text,
        /// Índice en el registro `minecraft:chat_type`.
        chat_type: i32,
        sender: Text,
        target: Option<Text>,
    },
    ServerData {
        motd: Text,
    },
    TabList {
        header: Text,
        footer: Text,
    },
    PlayerInfoUpdate {
        actions: u8,
        entries: Vec<PlayerInfoUpdate>,
    },
    BossEvent {
        uuid: Uuid,
        operation: BossEventOperation,
    },
    SetTitleText(Text),
    SetSubtitleText(Text),
    SetActionBarText(Text),
    SetTitlesAnimation {
        fade_in: i32,
        stay: i32,
        fade_out: i32,
    },
    ClearTitles {
        reset: bool,
    },
    /// `method`: 0 crear, 1 quitar, 2 cambiar. Crear y cambiar llevan nombre y forma.
    SetObjective {
        name: String,
        method: u8,
        display_name: Text,
        hearts: bool,
    },
    SetDisplayObjective {
        slot: i32,
        objective: String,
    },
    SetScore {
        holder: String,
        objective: String,
        value: i32,
    },
    ResetScore {
        holder: String,
        objective: Option<String>,
    },
    SetPlayerTeam {
        name: String,
        action: TeamAction,
    },
    /// Cambios de bloque de una sección de 16³: (posición local `x<<8|z<<4|y`, estado).
    SectionBlocksUpdate {
        section: (i32, i32, i32),
        changes: Vec<(u16, i32)>,
    },
    /// Canal de plugin en juego (`minecraft:brand`...).
    CustomPayload {
        channel: String,
        data: Vec<u8>,
    },
    /// Canal de plugin durante la configuración.
    ConfigCustomPayload {
        channel: String,
        data: Vec<u8>,
    },
    /// `ClientboundEntityEventPacket`: entre otros, el nivel de operador (24–28).
    EntityEvent {
        entity_id: i32,
        event: u8,
    },
    /// Desconexión en juego con un componente con formato o traducible.
    Disconnect {
        reason: Text,
    },
    /// Desconexión en el login (el motivo va en JSON en ese estado).
    LoginDisconnect {
        reason: Text,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerboundServerPacket {
    /// Petición de autocompletado: la línea con la barra.
    CommandSuggestion {
        id: i32,
        command: String,
    },
    /// El cliente terminó de procesar un lote de chunks y dice cuántos por tic quiere.
    ChunkBatchReceived {
        chunks_per_tick: f32,
    },
    CustomPayload {
        channel: String,
        data: Vec<u8>,
    },
    /// F3+F4: cambio de modo desde el selector del cliente.
    ChangeGameMode {
        mode: i32,
    },
    /// Acuse de mensajes de chat vistos.
    ChatAck {
        offset: i32,
    },
    /// El cliente terminó su tic (26.x): marca el ritmo del anti-trampas de velocidad.
    ClientTickEnd,
}
