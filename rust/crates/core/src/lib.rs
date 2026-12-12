//! Platform-independent logic of Input Device Interceptor. No Windows or UI dependencies.
//!
//! - [`model`]: device data, [`model::InputEvent`], [`model::Guid`], device-naming helpers.
//! - [`tables`]: names and default behaviors of virtual keys and HID usages.
//! - [`triggers`]: mappable trigger ids (`key:AF`, `hid:000C:00E9`, `touch:up`...).
//! - [`decode`]: [`decode::Decoder`] turns raw keyboard/mouse/HID input into events.
//! - [`mapping`]: rules and the [`mapping::MappingEngine`]; actions are returned as data.
//! - [`key_block`]: the [`key_block::KeyBlocker`] state machine for the low-level keyboard hook.
//! - [`touch`]: touch-blocking preferences and the [`touch::TouchBlockSession`].
//! - [`store`]: the JSON files shared with the C# app.
//! - [`volume`]: saved default volumes of audio devices.
//! - [`text`]: .NET-compatible number formatting.

pub mod decode;
pub mod key_block;
pub mod mapping;
pub mod model;
pub mod store;
pub mod tables;
pub mod text;
pub mod touch;
pub mod triggers;
pub mod volume;
