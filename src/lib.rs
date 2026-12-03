pub mod bans;
pub mod colors;
pub mod battlenet;
pub mod commands;
pub mod config;
pub mod diagnostics;
pub mod discovery;
pub mod ds_level;
pub mod ds_report;
pub mod end_panel;
pub mod game_control;
pub mod engine;
pub mod hosting;
pub mod joining;
pub mod protocol;
pub mod protocol_log;
pub mod recovery;
pub mod replay;
pub mod stats;
pub mod transport;
pub mod welcome;
pub mod w3c_patch;
pub mod window_capture;

pub mod background;
mod host_identity;
#[cfg(test)]
mod tests;

#[cfg(windows)]
mod background_audio;
#[cfg(windows)]
mod background_launcher;
#[cfg(windows)]
mod background_window;
