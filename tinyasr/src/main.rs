//! Entrypoint for the TinyASR Home Assistant Wyoming Protocol server.

use std::sync::Arc;

use anyhow::{Context, Result};
use clap::Parser;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use tinyasr_wyoming::config::{AppConfig, CliArgs, healthcheck_addr, parse_tcp_uri};
use tinyasr_wyoming::engine::TinyAsrEngine;
use tinyasr_wyoming::server::run_server;
use tinyasr_wyoming::wyoming::healthcheck;
use tinyasr_wyoming::zeroconf;

#[tokio::main]
async fn main() -> Result<()> {
    let args = CliArgs::parse();

    if args.healthcheck {
        let addr = healthcheck_addr(parse_tcp_uri(&args.uri).context("parse healthcheck URI")?);
        healthcheck(addr).await.context("wyoming healthcheck")?;
        return Ok(());
    }

    let config = AppConfig::from_cli(&args).context("load runtime configuration")?;
    init_tracing(config.debug_logging);

    info!(
        version = env!("CARGO_PKG_VERSION"),
        listen = %config.listen_addr,
        models_dir = %config.models_dir.display(),
        model = ?config.model,
        language = ?config.language,
        threads = config.threads,
        beam_size = config.beam_size,
        streaming = config.streaming,
        local_files_only = config.local_files_only,
        "starting tinyasr-wyoming"
    );

    let engine = Arc::new(TinyAsrEngine::new(config.clone()).context("create TinyASR engine")?);
    engine.preload().await.context("preload TinyASR models")?;

    let listener = TcpListener::bind(config.listen_addr)
        .await
        .with_context(|| format!("bind TCP listener on {}", config.listen_addr))?;

    let _zeroconf = if config.zeroconf {
        zeroconf::start_advertisement(config.listen_addr.port())
    } else {
        None
    };

    let shutdown = CancellationToken::new();
    let signal_token = shutdown.clone();
    tokio::spawn(async move {
        wait_for_shutdown_signal().await;
        signal_token.cancel();
    });

    run_server(listener, engine, shutdown)
        .await
        .context("Wyoming server exited with error")?;

    info!("tinyasr-wyoming stopped cleanly");
    Ok(())
}

fn init_tracing(debug: bool) {
    let default_level = if debug { "debug" } else { "info" };
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(format!("tinyasr_wyoming={default_level},warn")));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = match signal(SignalKind::terminate()) {
            Ok(s) => s,
            Err(err) => {
                warn!(error = %err, "failed to install SIGTERM handler");
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                info!("received SIGINT");
            }
            _ = sigterm.recv() => {
                info!("received SIGTERM");
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
        info!("received Ctrl+C");
    }
}
