//! Bus de plugins y lectura de jars de Paper y Fabric.
//!
//! El bus vive en el proceso de Rust. Paper y Fabric, cuando hay jars, solo
//! avisan de los mismos hechos. Un mod con Mixin no se carga: no hay clases
//! `net.minecraft` que reescribir.

mod java_host;
mod zip_jar;

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use mc_network::ports::game_events::{
    BlockChange, ChatLine, DamageHit, EventKind, GameEvents, PlayerActor, PluginMessage, EVENT_KIND_COUNT,
};

pub use java_host::{scan_dirs, JarReport, ScanReport};

type Callback<T> = std::sync::Arc<dyn Fn(&mut T) + Send + Sync>;

/// Oyentes de Rust y la cola del planificador (el hilo del tic la vacía).
pub struct PluginBus {
    counts: [AtomicUsize; EVENT_KIND_COUNT],
    block_break: Mutex<Vec<Callback<BlockChange>>>,
    block_place: Mutex<Vec<Callback<BlockChange>>>,
    chat: Mutex<Vec<Callback<ChatLine>>>,
    command: Mutex<Vec<Callback<ChatLine>>>,
    damage: Mutex<Vec<Callback<DamageHit>>>,
    join: Mutex<Vec<Callback<PlayerActor>>>,
    quit: Mutex<Vec<Callback<PlayerActor>>>,
    plugin_message: Mutex<Vec<Callback<PluginMessage>>>,
    tasks: Mutex<VecDeque<Box<dyn FnOnce() + Send>>>,
    errors: Mutex<Vec<String>>,
}

impl PluginBus {
    pub fn new() -> Self {
        Self {
            counts: std::array::from_fn(|_| AtomicUsize::new(0)),
            block_break: Mutex::new(Vec::new()),
            block_place: Mutex::new(Vec::new()),
            chat: Mutex::new(Vec::new()),
            command: Mutex::new(Vec::new()),
            damage: Mutex::new(Vec::new()),
            join: Mutex::new(Vec::new()),
            quit: Mutex::new(Vec::new()),
            plugin_message: Mutex::new(Vec::new()),
            tasks: Mutex::new(VecDeque::new()),
            errors: Mutex::new(Vec::new()),
        }
    }

    pub fn on_block_break(&self, listener: impl Fn(&mut BlockChange) + Send + Sync + 'static) {
        self.push(EventKind::BlockBreak, &self.block_break, listener);
    }

    pub fn on_block_place(&self, listener: impl Fn(&mut BlockChange) + Send + Sync + 'static) {
        self.push(EventKind::BlockPlace, &self.block_place, listener);
    }

    pub fn on_chat(&self, listener: impl Fn(&mut ChatLine) + Send + Sync + 'static) {
        self.push(EventKind::Chat, &self.chat, listener);
    }

    pub fn on_command(&self, listener: impl Fn(&mut ChatLine) + Send + Sync + 'static) {
        self.push(EventKind::Command, &self.command, listener);
    }

    pub fn on_damage(&self, listener: impl Fn(&mut DamageHit) + Send + Sync + 'static) {
        self.push(EventKind::Damage, &self.damage, listener);
    }

    pub fn on_join(&self, listener: impl Fn(&mut PlayerActor) + Send + Sync + 'static) {
        self.push(EventKind::Join, &self.join, listener);
    }

    pub fn on_quit(&self, listener: impl Fn(&mut PlayerActor) + Send + Sync + 'static) {
        self.push(EventKind::Quit, &self.quit, listener);
    }

    pub fn on_plugin_message(&self, listener: impl Fn(&mut PluginMessage) + Send + Sync + 'static) {
        self.push(EventKind::PluginMessage, &self.plugin_message, listener);
    }

    /// Trabajo para el hilo del tic. Un plugin no toca el mundo desde otro hilo.
    pub fn schedule(&self, task: impl FnOnce() + Send + 'static) {
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(Box::new(task));
    }

    /// Corre la cola. Un pánico se anota y el tic sigue.
    pub fn drain(&self) -> Vec<String> {
        let tasks: Vec<_> = self
            .tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect();
        for task in tasks {
            if catch_unwind(AssertUnwindSafe(task)).is_err() {
                self.note("una tarea de plugin entró en pánico");
            }
        }
        std::mem::take(&mut *self.errors.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn push<T: 'static>(
        &self,
        kind: EventKind,
        slot: &Mutex<Vec<Callback<T>>>,
        listener: impl Fn(&mut T) + Send + Sync + 'static,
    ) {
        slot.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(std::sync::Arc::new(listener));
        self.counts[kind as usize].fetch_add(1, Ordering::SeqCst);
    }

    fn note(&self, message: &str) {
        self.errors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(message.to_owned());
    }

    fn each<T>(list: &Mutex<Vec<Callback<T>>>, event: &mut T, errors: &Mutex<Vec<String>>) {
        let listeners: Vec<_> = list.lock().unwrap_or_else(PoisonError::into_inner).clone();
        for listener in listeners {
            if catch_unwind(AssertUnwindSafe(|| listener(event))).is_err() {
                errors
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push("un oyente de plugin entró en pánico".to_owned());
            }
        }
    }
}

impl Default for PluginBus {
    fn default() -> Self {
        Self::new()
    }
}

impl GameEvents for PluginBus {
    fn listeners(&self, kind: EventKind) -> usize {
        self.counts[kind as usize].load(Ordering::SeqCst)
    }

    fn player_join(&self, player: &PlayerActor) {
        let mut player = player.clone();
        Self::each(&self.join, &mut player, &self.errors);
    }

    fn player_quit(&self, player: &PlayerActor) {
        let mut player = player.clone();
        Self::each(&self.quit, &mut player, &self.errors);
    }

    fn block_break(&self, event: &mut BlockChange) {
        Self::each(&self.block_break, event, &self.errors);
    }

    fn block_place(&self, event: &mut BlockChange) {
        Self::each(&self.block_place, event, &self.errors);
    }

    fn chat(&self, event: &mut ChatLine) {
        Self::each(&self.chat, event, &self.errors);
    }

    fn command(&self, event: &mut ChatLine) {
        Self::each(&self.command, event, &self.errors);
    }

    fn damage(&self, event: &mut DamageHit) {
        Self::each(&self.damage, event, &self.errors);
    }

    fn plugin_message(&self, event: &PluginMessage) {
        let mut event = event.clone();
        Self::each(&self.plugin_message, &mut event, &self.errors);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_oyentes_el_contador_esta_a_cero_y_cancelar_rompe_el_bloque() {
        let bus = PluginBus::new();
        assert_eq!(bus.listeners(EventKind::BlockBreak), 0);
        bus.on_block_break(|event| event.cancelled = true);
        assert_eq!(bus.listeners(EventKind::BlockBreak), 1);
        let mut event = BlockChange {
            player: PlayerActor {
                entity_id: 1,
                name: "ana".to_owned(),
                uuid: [0; 16],
            },
            x: 0,
            y: 64,
            z: 0,
            state: 1,
            cancelled: false,
        };
        bus.block_break(&mut event);
        assert!(event.cancelled);
    }

    #[test]
    fn el_planificador_corre_en_el_vaciado_y_un_panico_no_para_el_resto() {
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;

        let bus = PluginBus::new();
        bus.schedule(|| panic!("plugin"));
        let seen = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&seen);
        bus.schedule(move || flag.store(true, Ordering::SeqCst));
        let errors = bus.drain();
        assert_eq!(errors.len(), 1);
        assert!(seen.load(Ordering::SeqCst));
    }
}
