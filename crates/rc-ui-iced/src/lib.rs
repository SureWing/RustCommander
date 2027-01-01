//! RustCommander next-generation UI built on `iced` (Elm architecture).
//!
//! Layering (see `docs/iced-rewrite/ARCHITECTURE.md`):
//!
//! ```text
//!  view/ + widgets/ + theme   (iced only: render AppState, emit Message)
//!          │ Message
//!  app.rs                      (iced glue: update/subscription, Effect -> Task)
//!          │ UiAction / BackendEvent         ▲ Effect
//!  state/                      (UI-agnostic presenter, NO iced imports, unit-tested)
//!          │
//!  services/                   (async executors -> rc-vfs / rc-core / rc-platform)
//! ```
//!
//! Rule of thumb: anything that decides *what happens* lives in `state/`; anything that
//! decides *how it looks* lives in `view/`; anything that *touches the OS* lives in
//! `services/` or `platform.rs`.

pub mod app;
pub mod keymap;
pub mod message;
pub mod platform;
pub mod services;
pub mod state;
pub mod subscriptions;
pub mod theme;
pub mod view;
pub mod widgets;

pub use app::{run, BootConfig, LaunchOptions};
