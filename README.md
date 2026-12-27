# TinyASR for Home Assistant

A pure-Rust Home Assistant app (2026 App Store specification) that runs [Telegram TinyASR](https://github.com/dkaraush/tinyasr) quantized INT4 speech-to-text over the **Wyoming Protocol**, designed for **Raspberry Pi 5 (`aarch64`)** and `amd64`.

[![Open your Home Assistant instance and show the add app repository dialog with a specific repository URL pre-filled.](https://my.home-assistant.io/badges/supervisor_add_addon_repository.svg)](https://my.home-assistant.io/redirect/supervisor_add_addon_repository/?repository_url=https%3A%2F%2Fgithub.com%2FJustACluelessKidAtSchool%2FTinyASR-HA)

## Highlights

- **Tiny footprint**: ~30–38 MiB gzipped quantized INT4 model per language pack (~46 MB in RAM), streamed and decompressed automatically from [`TelegramMessenger/TinyASR`](https://huggingface.co/TelegramMessenger/TinyASR).
- **Fast on Raspberry Pi 5**: `tinyasr` uses hand-written SIMD kernels with runtime CPU feature detection (`dotprod`, `i8mm`, and NEON on `aarch64`; AVX/AVX2/AVX-512 on `x86_64`).
- **Pure Rust Wyoming server**: Zero Python, zero CTranslate2/PyTorch/ONNX Runtime, clean `s6-overlay` v3 service layout, Supervisor auto-discovery, optional mDNS/Zeroconf advertisement, and graceful shutdown.
- **Full feature support**:
  - 38 model packs covering 75 languages and script variants (plus `auto` detection via `tinylid`).
  - Built-in Silero VAD and end-of-turn detection.
  - Optional live transcript streaming (`transcript-start` / `transcript-chunk` / `transcript-stop`).
  - Optional paragraph formatting via `tinypar` (~700 KB).
  - Context biasing (`context_phrases` and Wyoming `transcript_names` / `transcript_terms`).
  - Local custom models (`.tzf`/`.tzf.gz`) via `/config/models/` or HTTP(S) URLs.

## Installation

1. Click the badge above, **or** in Home Assistant go to **Settings → Apps → App Store → ⋮ → Repositories** and add:
   ```text
   https://github.com/JustACluelessKidAtSchool/TinyASR-HA
   ```
2. Install **TinyASR**. By default, `tinyasr/config.yaml` omits `image:` so Home Assistant Supervisor builds the container directly on your Pi 5 with zero external registry setup.
3. Start **TinyASR**. On first start it downloads `silero_vad.onnx.gz` and the model pack for your configured `language` (default: `en` → `en-ru-uk.tzf.gz`) into `/data/models/`.
4. Confirm the auto-discovered **TinyASR** integration under **Settings → Devices & Services** and select it as your **Speech-to-Text** engine in your **Assist** pipeline.

## Configuration

| Option | Default | Description |
| --- | --- | --- |
| `model` | `auto` | TinyASR model pack ID, `auto`, or `custom`. |
| `custom_model` | _(unset)_ | Local `.tzf`/`.tzf.gz` path (e.g. `/config/models/model.tzf`) or URL when `model: custom`. |
| `language` | `en` | Default language code or `auto` (`tinylid`). |
| `beam_size` | `4` | Full-context decoding beam size (`1`–`8`). |
| `threads` | `0` | Worker threads (`0` = auto, up to 4 on ARM). |
| `streaming` | `false` | Advertise and emit Wyoming streaming transcript events. |
| `paragraph_formatting` | `false` | Enable optional `tinypar` (~700 KB) paragraph breaks for long transcripts. |
| `context_phrases` | _(unset)_ | Comma-separated hotwords/names for shallow-fusion biasing. |
| `local_files_only` | `false` | Disable Hugging Face downloads and use only local/cached models. |
| `zeroconf` | `true` | Advertise `_wyoming._tcp.local.` over mDNS in addition to Supervisor discovery. |
| `debug_logging` | `false` | Enable verbose `DEBUG` logging. |

## Repository Structure

```text
TinyASR-HA/
├── LICENSE                    # GPL-3.0-or-later
├── README.md
├── repository.yaml            # Home Assistant app repository metadata
├── .github/workflows/
│   ├── ci.yaml                # fmt, clippy, test, aarch64 cross-check, amd64+arm64 Docker builds
│   └── publish.yaml           # Optional multi-arch GHCR release publisher
└── tinyasr/
    ├── Cargo.toml             # Pure-Rust Wyoming server crate (pinned tinyasr rev)
    ├── Dockerfile             # Multi-stage rust:1-slim-trixie -> HA base-debian:trixie
    ├── config.yaml            # 2026 Home Assistant app manifest (app_config:rw)
    ├── DOCS.md
    ├── CHANGELOG.md
    ├── translations/en.yaml
    ├── rootfs/etc/s6-overlay/s6-rc.d/
    │   ├── tinyasr/           # longrun service
    │   └── discovery/         # oneshot Supervisor Wyoming discovery
    ├── src/                   # audio, catalog, config, downloader, engine, server, wyoming, zeroconf
    └── tests/                 # Wyoming TCP protocol integration tests
```

## License & Attribution

This project is licensed under **GPL-3.0-or-later** (see [LICENSE](LICENSE)) to match upstream `tinyasr` and its models.

- Speech recognition engine: [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr)
- Quantized INT4 models: [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR)
- Voice Activity Detection: [Silero VAD](https://github.com/snakers4/silero-vad) (MIT)
