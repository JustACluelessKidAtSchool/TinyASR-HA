//! Home Assistant Wyoming Protocol speech-to-text server powered by Telegram `tinyasr`.

#![forbid(unsafe_code)]

pub mod audio;
pub mod catalog;
pub mod config;
pub mod downloader;
pub mod engine;
pub mod server;
pub mod wyoming;
pub mod zeroconf;

// Compile-time check that upstream TinyASR models can be safely shared across Tokio worker threads.
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<tinyasr::Models>();
    assert_send_sync::<tinyasr::lid::Model>();
};
