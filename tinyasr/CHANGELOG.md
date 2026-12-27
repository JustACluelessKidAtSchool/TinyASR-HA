# Changelog

## 0.1.0

- Initial release of TinyASR Home Assistant App written in Rust.
- Integrates `dkaraush/tinyasr` with automatic download & gzip decompression of quantized INT4 packs from `TelegramMessenger/TinyASR`, Silero VAD, optional `tinylid` auto language detection, and optional `tinypar` paragraph formatting.
- Full Wyoming Protocol TCP server with Supervisor auto-discovery, optional mDNS/Zeroconf advertisement, streaming transcript support, context phrase biasing, and audio format conversion to 16 kHz mono `f32`.
- Multi-stage Docker build targeting `aarch64` (Raspberry Pi 5 NEON/`dotprod`) and `amd64`.
