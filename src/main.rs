//! pricewatch: checks product prices once and emails a daily report.

mod app;
mod config;
mod evaluate;
mod extract;
mod fetch;
mod mailer;
mod report;
mod state;

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use chrono::Utc;
use clap::{Parser, Subcommand};
use tracing::{info, warn};
use url::Url;

use crate::fetch::{fetch_all, FetchOutcome, FetchSettings};
use crate::state::State;

const DEFAULT_CONFIG: &str = "productos.toml";
const EXAMPLE_CONFIG: &str = "productos.example.toml";

#[derive(Parser)]
#[command(
    name = "pricewatch",
    version,
    about = "Revisa precios de productos y envía un informe diario"
)]
struct Cli {
    /// Archivo de configuración con los productos.
    #[arg(long, global = true, default_value = DEFAULT_CONFIG)]
    config: PathBuf,

    /// Archivo de estado (historial de precios).
    #[arg(long, global = true, default_value = "data/state.json")]
    state: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Revisa todos los productos, actualiza el estado y envía el informe.
    Run {
        /// No escribe estado ni envía correo; imprime el informe.
        #[arg(long)]
        dry_run: bool,
        /// Usa fixtures en lugar de la red. Implica --dry-run.
        #[arg(long)]
        offline: bool,
        /// Carpeta de fixtures para --offline.
        #[arg(long, default_value = "tests/fixtures")]
        fixtures: PathBuf,
    },
    /// Prueba la extracción de una URL (útil para validar selectores).
    Check {
        url: String,
        #[arg(long)]
        price_selector: Option<String>,
        #[arg(long)]
        stock_selector: Option<String>,
        /// Usa fixtures en lugar de la red.
        #[arg(long)]
        offline: bool,
        #[arg(long, default_value = "tests/fixtures")]
        fixtures: PathBuf,
    },
}

#[tokio::main]
async fn main() {
    // Local convenience: load .env when present. Real runs use GitHub Secrets.
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "pricewatch=info".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    let result = match &cli.command {
        Command::Run {
            dry_run,
            offline,
            fixtures,
        } => run(&cli, *dry_run, *offline, fixtures).await,
        Command::Check {
            url,
            price_selector,
            stock_selector,
            offline,
            fixtures,
        } => {
            check(
                url,
                price_selector.as_deref(),
                stock_selector.as_deref(),
                *offline,
                fixtures,
            )
            .await
        }
    };

    if let Err(e) = result {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

/// Picks the config path; offline runs may fall back to the example file.
fn config_path(cli: &Cli, offline: bool) -> PathBuf {
    if offline && cli.config == Path::new(DEFAULT_CONFIG) && !cli.config.exists() {
        warn!("no existe {DEFAULT_CONFIG}; usando {EXAMPLE_CONFIG} en modo offline");
        return PathBuf::from(EXAMPLE_CONFIG);
    }
    cli.config.clone()
}

async fn run(cli: &Cli, dry_run: bool, offline: bool, fixtures: &Path) -> Result<()> {
    let dry_run = dry_run || offline;
    let cfg = config::load(&config_path(cli, offline))?;
    let mut state = State::load(&cli.state)?;
    let tz: chrono_tz::Tz = cfg
        .settings
        .timezone
        .parse()
        .context("zona horaria inválida")?;
    let today = Utc::now().with_timezone(&tz).date_naive();

    if !dry_run && !state.can_report(today) {
        info!("el informe de hoy ({today}) ya se envió; no hay nada que hacer");
        return Ok(());
    }

    // Fail fast on missing secrets, before spending requests on the sites.
    let mail = if dry_run {
        None
    } else {
        Some(mailer::from_env()?)
    };

    let urls: Vec<Url> = cfg.products.iter().map(|p| p.url.clone()).collect();
    let outcomes = if offline {
        app::offline_fetch(&urls, fixtures)
    } else {
        fetch_all(&FetchSettings::from_settings(&cfg.settings), &urls).await
    };
    log_outcomes(&outcomes);

    let report = app::build_report(&cfg, &mut state, &outcomes, today);
    info!("{}", report.summary());

    let Some(mail) = mail else {
        println!("{}", report.text());
        info!("modo de prueba: no se escribió estado ni se envió correo");
        return Ok(());
    };

    save_state(&state, &cli.state)?;

    if cfg.settings.send_only_if_changes && !report.has_events() {
        info!("sin cambios que reportar; no se envía correo");
        return Ok(());
    }

    mail.mailer
        .send(&mail.to, &report.subject(), &report.html(), &report.text())
        .await
        .context("no se pudo enviar el informe")?;
    info!("informe enviado con {}", mail.provider);

    state.mark_reported(today);
    save_state(&state, &cli.state)
}

fn save_state(state: &State, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("no se pudo crear {}", parent.display()))?;
    }
    state.save(path)
}

fn log_outcomes(outcomes: &[FetchOutcome]) {
    let failed = outcomes
        .iter()
        .filter(|o| matches!(o, FetchOutcome::Failed(_)))
        .count();
    if failed > 0 {
        warn!("{failed} de {} descargas fallaron", outcomes.len());
    }
}

async fn check(
    url: &str,
    price_selector: Option<&str>,
    stock_selector: Option<&str>,
    offline: bool,
    fixtures: &Path,
) -> Result<()> {
    let url = Url::parse(url).with_context(|| format!("URL inválida: {url}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        bail!("la URL debe ser http o https");
    }
    let urls = [url];
    let outcome = if offline {
        app::offline_fetch(&urls, fixtures)
    } else {
        let settings = config::Settings::default();
        fetch_all(&FetchSettings::from_settings(&settings), &urls).await
    }
    .remove(0);

    let html = match outcome {
        FetchOutcome::Page(html) => html,
        FetchOutcome::BlockedByRobots => bail!("bloqueado por robots.txt"),
        FetchOutcome::Failed(why) | FetchOutcome::Skipped(why) => bail!("{why}"),
    };

    let found = extract::extract(&html, price_selector, stock_selector)?;
    println!("Método: {}", found.method.label());
    println!(
        "Precio: {} {}",
        found.price,
        found.currency.as_deref().unwrap_or("(moneda no indicada)")
    );
    println!(
        "Disponibilidad: {}",
        match found.in_stock {
            Some(true) => "en stock",
            Some(false) => "agotado",
            None => "desconocida",
        }
    );
    Ok(())
}
