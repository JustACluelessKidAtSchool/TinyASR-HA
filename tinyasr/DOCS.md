# Home Assistant App: TinyASR

Run Telegram's **TinyASR** quantized INT4 speech-to-text engine locally in Rust over the **Wyoming Protocol**, built for **Raspberry Pi 5 (`aarch64`)** and `amd64`.

## Installation

1. In Home Assistant, go to **Settings → Apps → App Store → ⋮ → Repositories**.
2. Add `https://github.com/JustACluelessKidAtSchool/TinyASR-HA`.
3. Install **TinyASR** and start it. On first install, Home Assistant builds the Rust binary locally from source (using your Pi 5's ARM64 compiler) and downloads the required quantized INT4 model (~30–38 MiB) plus Silero VAD on first start.

## Home Assistant Integration

When TinyASR starts and passes its healthcheck, it registers itself via Supervisor discovery (`wyoming`). Go to **Settings → Devices & Services**, confirm the discovered **TinyASR** Wyoming integration, and select it as the Speech-to-Text engine in your **Assist** pipeline.

## Hardware Acceleration on Raspberry Pi 5

No extra configuration is required. `tinyasr` detects ARMv8.2 CPU features at runtime (`dotprod`, `i8mm`, and NEON on `aarch64`, and AVX/AVX2/AVX-512 on `x86_64`). Leaving `threads: 0` automatically uses up to 4 cores on ARM devices such as the Raspberry Pi 5.

## Configuration

| Option | Default | Description |
| --- | --- | --- |
| `model` | `auto` | TinyASR model pack (`.tzf.gz` from `TelegramMessenger/TinyASR`), `auto`, or `custom`. |
| `custom_model` | _(unset)_ | Local `.tzf`/`.tzf.gz` path (e.g. `/config/models/my.tzf`) or HTTP(S) URL when `model: custom`. |
| `language` | `en` | Default language code or `auto` (uses `tinylid` for spoken language detection). |
| `beam_size` | `4` | Full-context decoding beam width (`1`–`8`). `1` is greedy/fastest; `4` matches TinyASR's default. |
| `threads` | `0` | Inference worker threads (`0` = auto, up to 4 on ARM). |
| `streaming` | `false` | Advertise and emit Wyoming streaming transcript events (`transcript-start`/`chunk`/`stop`). |
| `paragraph_formatting` | `false` | Enable optional `tinypar` (~700 KB) paragraph breaks for long transcripts. |
| `context_phrases` | _(unset)_ | Comma-separated hotwords/names for shallow-fusion context biasing. |
| `local_files_only` | `false` | Disable Hugging Face downloads and use only cached/local model files. |
| `zeroconf` | `true` | Advertise `_wyoming._tcp.local.` over mDNS (in addition to Supervisor discovery). |
| `debug_logging` | `false` | Emit verbose `DEBUG` logs. |

### Custom Models

Place custom `.tzf` or `.tzf.gz` files inside the app's mapped config folder (`/config/models/` inside the container, visible on Home Assistant OS under `/app_configs/<slug>/models/` or `/addon_configs/<slug>/models/`), set `model: custom`, and set `custom_model: /config/models/your-model.tzf`.

## License & Attribution

- App & `tinyasr` library/models: **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**
- TinyASR engine: [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr)
- Models: [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR)
- Voice Activity Detection: [Silero VAD](https://github.com/snakers4/silero-vad) (MIT)
