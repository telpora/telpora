use std::borrow::Cow;
use std::process::ExitCode;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

const DEFAULT_CLI_SENTRY_DSN: &str = "https://a758d76e05236b18cb3fa44d238836c0@o4512568350343168.ingest.us.sentry.io/4512568379768832";

fn cli_telemetry_enabled() -> bool {
    if std::env::var("TELPORA_NO_TELEMETRY")
        .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        return false;
    }
    // Honor Desktop's persisted `crash_reporting = false` opt-out if present.
    if let Ok(cfg_dir) = telpora_client::resolve_config_dir()
        && let Ok(raw) = std::fs::read_to_string(cfg_dir.join("desktop.toml"))
        && let Ok(val) = toml::from_str::<toml::Value>(&raw)
        && val.get("crash_reporting").and_then(toml::Value::as_bool) == Some(false)
    {
        return false;
    }
    true
}

fn init_cli_sentry() -> Option<sentry::ClientInitGuard> {
    if !cli_telemetry_enabled() {
        return None;
    }

    let dsn = option_env!("TELPORA_CLI_SENTRY_DSN")
        .map(str::to_owned)
        .or_else(|| std::env::var("TELPORA_CLI_SENTRY_DSN").ok())
        .unwrap_or_else(|| DEFAULT_CLI_SENTRY_DSN.to_owned());
    let trimmed = dsn.trim();
    if trimmed.is_empty() {
        return None;
    }

    let release: Cow<'static, str> =
        format!("telpora-cli@{}", telpora_client::BUILD_VERSION).into();
    let environment: Cow<'static, str> = if cfg!(debug_assertions) {
        "development".into()
    } else {
        "production".into()
    };

    let sample_rate = if cfg!(debug_assertions) { 1.0 } else { 0.1 };
    let opts = sentry::ClientOptions::new()
        .release(release)
        .environment(environment)
        .send_default_pii(false)
        .traces_sample_rate(sample_rate)
        .before_send(|mut event| {
            if let Some(msg) = event.message.take() {
                event.message = Some(telpora_client::redact_secrets_for_sentry(&msg));
            }
            for exc in &mut event.exception.values {
                if let Some(val) = exc.value.take() {
                    exc.value = Some(telpora_client::redact_secrets_for_sentry(&val));
                }
            }
            Some(event)
        });

    let guard = sentry::init((trimmed, opts));
    Some(guard)
}

fn main() -> ExitCode {
    let _sentry_guard = init_cli_sentry();

    // Always write logs to stderr so `telpora mcp` stdout JSON-RPC framing stays pristine.
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let fmt_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_target(false);
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt_layer)
        .with(
            sentry::integrations::tracing::SpanLayer::new()
                .with_filter(tracing_subscriber::filter::LevelFilter::INFO),
        )
        .with(
            sentry::integrations::tracing::LogLayer::new()
                .with_filter(tracing_subscriber::filter::LevelFilter::INFO),
        )
        .with(
            sentry::integrations::tracing::ErrorLayer::new()
                .with_filter(tracing_subscriber::filter::LevelFilter::ERROR),
        )
        .init();

    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        eprintln!("error: failed starting async runtime");
        return ExitCode::FAILURE;
    };

    rt.block_on(async {
        match telpora_cli::cli::run().await {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                telpora_cli::ui::error(&err);
                ExitCode::FAILURE
            }
        }
    })
}
