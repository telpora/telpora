// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::borrow::Cow;

const DEFAULT_DESKTOP_SENTRY_DSN: &str = "https://9fd0b0c6d781c337c2611b5e4a0a19b3@o4512568350343168.ingest.us.sentry.io/4512568379572224";

fn init_desktop_sentry() -> Option<sentry::ClientInitGuard> {
    if std::env::var("TELPORA_NO_TELEMETRY")
        .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        return None;
    }

    let prefs = desktop_lib::state::DesktopPrefs::load();
    desktop_lib::state::set_crash_reporting_enabled(prefs.crash_reporting);

    let dsn = option_env!("TELPORA_SENTRY_DSN")
        .map(str::to_owned)
        .or_else(|| std::env::var("TELPORA_SENTRY_DSN").ok())
        .or_else(|| std::env::var("SENTRY_DSN").ok())
        .unwrap_or_else(|| DEFAULT_DESKTOP_SENTRY_DSN.to_owned());

    let trimmed = dsn.trim();
    if trimmed.is_empty() {
        return None;
    }

    let release: Cow<'static, str> =
        format!("telpora-desktop@{}", telpora_client::BUILD_VERSION).into();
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
            if !desktop_lib::state::crash_reporting_enabled() {
                return None;
            }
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

fn main() {
    if std::env::args().any(|a| a == "--spawn-daemon") {
        desktop_lib::spawn_daemon_headless();
        return;
    }

    // Avoid WebKitGTK GBM/DMA-BUF blank-window & protocol crash on Linux Wayland + NVIDIA.
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
            && std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::path::Path::new("/proc/driver/nvidia/version").exists()
        {
            unsafe {
                std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
            }
        }
    }

    let _sentry_guard = init_desktop_sentry();
    desktop_lib::run()
}
