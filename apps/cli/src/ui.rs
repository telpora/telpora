//! Centralized Telpora CLI Design System (`Option A`).
//!
//! Provides terminal-capability-aware styling (TrueColor `#c4e58a` -> 256-color -> 16-color -> plain),
//! styled `clap` help output, clickable OSC-8 hyperlinks, aligned ANSI-aware tables,
//! live request stream formatting, semantic status badges, and non-TTY-safe spinners.

use std::io::IsTerminal;
use std::time::Duration;

use anstyle::{Ansi256Color, AnsiColor, Color, RgbColor, Style};
use clap::builder::styling::Styles as ClapStyles;
use indicatif::{ProgressBar, ProgressStyle};
use telpora_client::tunnel::manager::ManagedTunnelSnapshot;

/// Detected terminal color capability tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorTier {
    None,
    Ansi16,
    Ansi256,
    TrueColor,
}

impl ColorTier {
    /// Detects the appropriate color tier for `stdout`.
    #[must_use]
    pub fn detect_stdout() -> Self {
        Self::detect(std::io::stdout().is_terminal())
    }

    /// Detects the appropriate color tier for `stderr`.
    #[must_use]
    pub fn detect_stderr() -> Self {
        Self::detect(std::io::stderr().is_terminal())
    }

    #[must_use]
    fn detect(is_tty: bool) -> Self {
        if std::env::var_os("NO_COLOR").is_some() {
            return Self::None;
        }
        if std::env::var("CLICOLOR").is_ok_and(|v| v.trim() == "0") {
            return Self::None;
        }
        if std::env::var("TERM").is_ok_and(|v| v.eq_ignore_ascii_case("dumb")) {
            return Self::None;
        }

        let force = std::env::var("CLICOLOR_FORCE").is_ok_and(|v| !v.is_empty() && v != "0")
            || std::env::var("FORCE_COLOR").is_ok_and(|v| !v.is_empty() && v != "0");

        if !is_tty && !force {
            return Self::None;
        }

        if std::env::var("COLORTERM")
            .is_ok_and(|v| v.eq_ignore_ascii_case("truecolor") || v.eq_ignore_ascii_case("24bit"))
            || std::env::var_os("WT_SESSION").is_some()
            || std::env::var("TERM_PROGRAM").is_ok_and(|v| {
                matches!(
                    v.as_str(),
                    "iTerm.app" | "WezTerm" | "vscode" | "ghostty" | "WarpTerminal" | "Hyper"
                )
            })
        {
            return Self::TrueColor;
        }

        if std::env::var("TERM").is_ok_and(|v| v.contains("256color")) {
            return Self::Ansi256;
        }

        Self::Ansi16
    }

    #[must_use]
    pub fn is_enabled(self) -> bool {
        self != Self::None
    }

    /// Telpora signature lime accent (`#c4e58a` in TrueColor).
    #[must_use]
    pub fn brand(self) -> Style {
        match self {
            Self::None => Style::new(),
            Self::TrueColor => Style::new().fg_color(Some(Color::Rgb(RgbColor(196, 229, 138)))),
            Self::Ansi256 => Style::new().fg_color(Some(Color::Ansi256(Ansi256Color(150)))),
            Self::Ansi16 => Style::new().fg_color(Some(Color::Ansi(AnsiColor::Green))),
        }
    }

    #[must_use]
    pub fn brand_bold(self) -> Style {
        if self.is_enabled() {
            self.brand().bold()
        } else {
            Style::new()
        }
    }

    #[must_use]
    pub fn bold(self) -> Style {
        if self.is_enabled() {
            Style::new().bold()
        } else {
            Style::new()
        }
    }

    #[must_use]
    pub fn dimmed(self) -> Style {
        if self.is_enabled() {
            Style::new().dimmed()
        } else {
            Style::new()
        }
    }

    #[must_use]
    pub fn green(self) -> Style {
        if self.is_enabled() {
            Style::new().fg_color(Some(Color::Ansi(AnsiColor::Green)))
        } else {
            Style::new()
        }
    }

    #[must_use]
    pub fn cyan(self) -> Style {
        if self.is_enabled() {
            Style::new().fg_color(Some(Color::Ansi(AnsiColor::Cyan)))
        } else {
            Style::new()
        }
    }

    #[must_use]
    pub fn yellow(self) -> Style {
        if self.is_enabled() {
            Style::new().fg_color(Some(Color::Ansi(AnsiColor::Yellow)))
        } else {
            Style::new()
        }
    }

    #[must_use]
    pub fn red(self) -> Style {
        if self.is_enabled() {
            Style::new().fg_color(Some(Color::Ansi(AnsiColor::Red)))
        } else {
            Style::new()
        }
    }

    #[must_use]
    pub fn red_bold(self) -> Style {
        if self.is_enabled() {
            self.red().bold()
        } else {
            Style::new()
        }
    }

    #[must_use]
    pub fn paint(self, style: Style, text: &str) -> String {
        if !self.is_enabled() {
            return text.to_owned();
        }
        format!("{style}{text}{style:#}")
    }
}

/// Returns Telpora-branded `clap` v4 help and error styles.
#[must_use]
pub fn clap_styles() -> ClapStyles {
    let tier = ColorTier::detect_stdout();
    let header = if tier.is_enabled() {
        tier.brand().bold()
    } else {
        Style::new()
            .bold()
            .fg_color(Some(Color::Ansi(AnsiColor::Green)))
    };

    ClapStyles::styled()
        .header(header)
        .usage(header)
        .literal(
            Style::new()
                .bold()
                .fg_color(Some(Color::Ansi(AnsiColor::Cyan))),
        )
        .placeholder(Style::new().dimmed())
        .valid(Style::new().fg_color(Some(Color::Ansi(AnsiColor::Green))))
        .invalid(
            Style::new()
                .bold()
                .fg_color(Some(Color::Ansi(AnsiColor::Yellow))),
        )
        .error(
            Style::new()
                .bold()
                .fg_color(Some(Color::Ansi(AnsiColor::Red))),
        )
}

/// Wraps a URL in an OSC-8 clickable terminal hyperlink when stdout is an interactive color TTY.
#[must_use]
pub fn link(url: &str) -> String {
    link_with_tier(ColorTier::detect_stdout(), url)
}

#[must_use]
pub fn link_with_tier(tier: ColorTier, url: &str) -> String {
    if !tier.is_enabled() {
        return url.to_owned();
    }
    let styled = tier.paint(tier.brand().underline(), url);
    format!("\x1b]8;;{url}\x1b\\{styled}\x1b]8;;\x1b\\")
}

/// Formats a compact brand header line (`● Telpora vX.Y.Z · <subtitle>`).
#[must_use]
pub fn brand_header(subtitle: &str) -> String {
    let tier = ColorTier::detect_stdout();
    let dot = tier.paint(tier.brand_bold(), "●");
    let name = tier.paint(tier.bold(), "Telpora");
    let ver = tier.paint(
        tier.dimmed(),
        &format!("v{}", telpora_client::BUILD_VERSION),
    );
    if subtitle.is_empty() {
        format!("{dot} {name} {ver}")
    } else {
        let sub = tier.paint(tier.dimmed(), &format!("· {subtitle}"));
        format!("{dot} {name} {ver} {sub}")
    }
}

/// Formats a semantic status badge (`● connected`, `◐ reconnecting`, `✕ stopped`).
#[must_use]
pub fn status_badge(status: &str) -> String {
    status_badge_with_tier(ColorTier::detect_stdout(), status)
}

#[must_use]
pub fn status_badge_with_tier(tier: ColorTier, status: &str) -> String {
    match status.to_ascii_lowercase().as_str() {
        "connected" | "online" | "active" | "running" | "ready" => {
            tier.paint(tier.brand_bold(), &format!("● {status}"))
        }
        "connecting" | "reconnecting" | "pending" | "draining" => {
            tier.paint(tier.yellow(), &format!("◐ {status}"))
        }
        "stopped" | "closed" | "disconnected" | "offline" => {
            tier.paint(tier.dimmed(), &format!("○ {status}"))
        }
        "error" | "failed" | "rejected" => tier.paint(tier.red_bold(), &format!("✕ {status}")),
        _ => tier.paint(tier.dimmed(), &format!("• {status}")),
    }
}

/// Formats a right-aligned dimmed label + value key-value row.
#[must_use]
pub fn kv(label: &str, value: &str) -> String {
    let tier = ColorTier::detect_stdout();
    let k = tier.paint(tier.dimmed(), &format!("{label:>11}"));
    format!("  {k}  {value}")
}

/// Prints a clean, aligned startup session card for a newly started or attached tunnel.
pub fn print_tunnel_card(
    snap: &ManagedTunnelSnapshot,
    inspector_url: Option<&str>,
    detached: bool,
) {
    print_tunnel_card_mode(snap, inspector_url, detached, false);
}

/// Prints a session card when attaching to an already-running tunnel (`Ctrl+C` detaches without stopping).
pub fn print_tunnel_card_attached(snap: &ManagedTunnelSnapshot, inspector_url: Option<&str>) {
    print_tunnel_card_mode(snap, inspector_url, false, true);
}

fn print_tunnel_card_mode(
    snap: &ManagedTunnelSnapshot,
    inspector_url: Option<&str>,
    detached: bool,
    attached_mode: bool,
) {
    let tier = ColorTier::detect_stdout();
    println!();
    println!(
        "{}",
        brand_header(&format!("{} ({})", snap.profile, snap.id))
    );
    println!();
    println!("{}", kv("Status", &status_badge(&snap.status)));
    if let Some(ref region) = snap.region {
        println!("{}", kv("Region", region));
    }
    for url in &snap.public_urls {
        let arrow = tier.paint(tier.dimmed(), "→");
        let target = tier.paint(tier.bold(), &snap.local_target);
        println!(
            "{}",
            kv("Forwarding", &format!("{}  {arrow}  {target}", link(url)))
        );
    }
    if snap.local_https_detected {
        println!(
            "{}",
            kv(
                "Local TLS",
                &tier.paint(tier.green(), "verified local HTTPS (:443)")
            )
        );
    }
    if let Some(ref fallback) = snap.local_https_fallback_reason {
        println!("{}", kv("TLS Note", &tier.paint(tier.yellow(), fallback)));
    }
    if let Some(insp) = inspector_url {
        println!("{}", kv("Inspector", &link(insp)));
    }
    println!();
    if detached {
        println!(
            "{}",
            hint_line(&format!(
                "Running in background via telporad. Re-attach with `telpora attach {}` or stop with `telpora stop {}`.",
                snap.id, snap.id
            ))
        );
    } else if attached_mode {
        println!(
            "{}",
            tier.paint(
                tier.dimmed(),
                "  Attached to live traffic (Ctrl+C to detach; tunnel keeps running)..."
            )
        );
    } else {
        println!(
            "{}",
            tier.paint(
                tier.dimmed(),
                "  Streaming live traffic (Ctrl+C to stop)..."
            )
        );
    }
}

/// Formats a single live HTTP request stream line (`HH:MM:SS  200  POST    /webhooks/stripe  14ms  [stripe]`).
#[must_use]
pub fn format_request_line(
    tier: ColorTier,
    timestamp: &str,
    status: u16,
    method: &str,
    path: &str,
    duration_ms: u64,
    provider: Option<&str>,
) -> String {
    let ts = tier.paint(tier.dimmed(), timestamp);
    let status_style = match status {
        200..=299 => tier.green(),
        300..=399 => tier.cyan(),
        400..=499 => tier.yellow(),
        500..=599 => tier.red_bold(),
        _ => tier.dimmed(),
    };
    let status_str = tier.paint(status_style, &format!("{status:>3}"));
    let method_str = tier.paint(tier.bold(), &format!("{method:<6}"));
    let latency = tier.paint(tier.dimmed(), &format!("{duration_ms}ms"));
    let badge = provider
        .map(|p| format!("  {}", tier.paint(tier.brand(), &format!("[{p}]"))))
        .unwrap_or_default();
    format!("  {ts}  {status_str}  {method_str} {path}  {latency}{badge}")
}

/// Prints a formatted live HTTP request line to `stdout` with the current local UTC `HH:MM:SS`.
pub fn print_request_line(
    status: u16,
    method: &str,
    path: &str,
    duration_ms: u64,
    provider: Option<&str>,
) {
    let now = time::OffsetDateTime::now_utc();
    let ts = format!("{:02}:{:02}:{:02}", now.hour(), now.minute(), now.second());
    println!(
        "{}",
        format_request_line(
            ColorTier::detect_stdout(),
            &ts,
            status,
            method,
            path,
            duration_ms,
            provider,
        )
    );
}

/// Prints a clean callout for a dismissible proxy/mixed-content warning on `stderr`.
pub fn print_proxy_warning(
    title: &str,
    sample_url: &str,
    file_hint: &str,
    fix_snippet: &str,
    dismiss_key: &str,
) {
    let tier = ColorTier::detect_stderr();
    let badge = tier.paint(tier.yellow().bold(), "! proxy");
    let sample = tier.paint(tier.dimmed(), &format!("(sample: {sample_url})"));
    let fix_label = tier.paint(tier.dimmed(), &format!("Fix ({file_hint}):"));
    let fix_code = tier.paint(tier.cyan(), fix_snippet);
    let dismiss = tier.paint(
        tier.dimmed(),
        &format!("Dismiss forever: telpora config warning dismiss \"{dismiss_key}\""),
    );
    eprintln!(
        "\n  {badge}  {title} {sample}\n           {fix_label} {fix_code}\n           {dismiss}\n"
    );
}

#[must_use]
pub fn hint_line(msg: &str) -> String {
    let tier = ColorTier::detect_stdout();
    let arrow = tier.paint(tier.dimmed(), "→");
    let text = tier.paint(tier.dimmed(), msg);
    format!("  {arrow} {text}")
}

/// Prints a success message (`✓ <msg>`) to `stdout`.
pub fn success(msg: &str) {
    let tier = ColorTier::detect_stdout();
    println!("{} {msg}", tier.paint(tier.brand_bold(), "✓"));
}

/// Prints an informational message (`● <msg>`) to `stdout`.
pub fn info(msg: &str) {
    let tier = ColorTier::detect_stdout();
    println!("{} {msg}", tier.paint(tier.cyan(), "●"));
}

/// Prints a warning message (`! <msg>`) to `stderr`.
pub fn warn(msg: &str) {
    let tier = ColorTier::detect_stderr();
    eprintln!("{} {msg}", tier.paint(tier.yellow().bold(), "!"));
}

/// Prints an error message (`✕ <msg>`) to `stderr`.
pub fn error(msg: &str) {
    let tier = ColorTier::detect_stderr();
    eprintln!("{} {msg}", tier.paint(tier.red_bold(), "✕"));
}

/// Non-TTY-safe terminal spinner for async operations (`login`, `share`, `daemon start`).
pub struct Spinner {
    bar: Option<ProgressBar>,
}

impl Spinner {
    /// Starts a spinner if `stdout` is an interactive TTY and `json_out` is `false`.
    #[must_use]
    pub fn start(message: impl Into<String>, json_out: bool) -> Self {
        if json_out || !std::io::stdout().is_terminal() || !ColorTier::detect_stdout().is_enabled()
        {
            return Self { bar: None };
        }
        let bar = ProgressBar::new_spinner();
        let style = ProgressStyle::with_template("  {spinner:.green} {msg}")
            .unwrap_or_else(|_| ProgressStyle::default_spinner())
            .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", "✓"]);
        bar.set_style(style);
        bar.set_message(message.into());
        bar.enable_steady_tick(Duration::from_millis(80));
        Self { bar: Some(bar) }
    }

    /// Stops and clears the spinner line before printing final output.
    pub fn finish_and_clear(mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }
}

/// Computes the visible display width of a string, stripping ANSI CSI (`\x1b[...m`)
/// and OSC-8 (`\x1b]8;;...\x1b\\`) escape sequences so colored tables align cleanly.
#[must_use]
pub fn visible_len(s: &str) -> usize {
    let mut chars = s.chars().peekable();
    let mut count = 0usize;
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    let _ = chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' && chars.peek() == Some(&'\\') {
                            let _ = chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else {
            count += 1;
        }
    }
    count
}

/// Clean borderless CLI table with automatic ANSI-aware column alignment.
pub struct Table {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    #[must_use]
    pub fn new(headers: &[&str]) -> Self {
        Self {
            headers: headers.iter().map(|h| (*h).to_owned()).collect(),
            rows: Vec::new(),
        }
    }

    pub fn add_row(&mut self, row: Vec<String>) {
        self.rows.push(row);
    }

    #[must_use]
    pub fn render_with_tier(&self, tier: ColorTier) -> String {
        let cols = self.headers.len();
        let mut widths: Vec<usize> = self.headers.iter().map(|h| visible_len(h)).collect();
        for row in &self.rows {
            for (idx, cell) in row.iter().enumerate().take(cols) {
                widths[idx] = widths[idx].max(visible_len(cell));
            }
        }

        let mut out = String::new();
        // Header row
        for (idx, header) in self.headers.iter().enumerate() {
            let styled = tier.paint(tier.dimmed().bold(), &header.to_ascii_uppercase());
            out.push_str(&styled);
            if idx + 1 < cols {
                let pad = widths[idx].saturating_sub(visible_len(header)) + 2;
                for _ in 0..pad {
                    out.push(' ');
                }
            }
        }
        out.push('\n');

        // Data rows
        for row in &self.rows {
            for (idx, cell) in row.iter().enumerate().take(cols) {
                out.push_str(cell);
                if idx + 1 < cols {
                    let pad = widths[idx].saturating_sub(visible_len(cell)) + 2;
                    for _ in 0..pad {
                        out.push(' ');
                    }
                }
            }
            out.push('\n');
        }
        out
    }

    pub fn print(&self) {
        print!("{}", self.render_with_tier(ColorTier::detect_stdout()));
    }
}

/// Opens a URL in the user's default OS browser.
pub fn open_in_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
}

/// Copies text to the OS clipboard using native platform utilities (`pbcopy`, `wl-copy`/`xclip`/`xsel`, `clip`).
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("clip", &[])];
    #[cfg(all(unix, not(target_os = "macos")))]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];

    let mut last_err = "no clipboard utility found".to_owned();
    for (bin, args) in candidates {
        match Command::new(bin)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                if child.wait().is_ok_and(|s| s.success()) {
                    return Ok(());
                }
                last_err = format!("{bin} exited with non-zero status");
            }
            Err(err) => {
                last_err = format!("{bin}: {err}");
            }
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_len_strips_csi_and_osc8_sequences() {
        let plain = "https://demo.telpora.app";
        let linked = link_with_tier(ColorTier::TrueColor, plain);
        assert_ne!(linked, plain);
        assert_eq!(visible_len(&linked), plain.len());

        let badge = status_badge_with_tier(ColorTier::Ansi16, "connected");
        assert_eq!(visible_len(&badge), "● connected".chars().count());
    }

    #[test]
    fn color_tier_none_emits_zero_ansi_escapes() {
        let line = format_request_line(
            ColorTier::None,
            "12:34:56",
            500,
            "POST",
            "/webhooks/stripe",
            42,
            Some("stripe"),
        );
        assert!(!line.contains('\x1b'));
        assert!(line.contains("500"));
        assert!(line.contains("POST"));
        assert!(line.contains("[stripe]"));
        assert_eq!(
            link_with_tier(ColorTier::None, "https://a.test"),
            "https://a.test"
        );
    }

    #[test]
    fn table_aligns_colored_cells_by_visible_width() {
        let mut table = Table::new(&["ID", "Status", "URL"]);
        table.add_row(vec![
            "t_1".into(),
            status_badge_with_tier(ColorTier::TrueColor, "connected"),
            "https://a.test".into(),
        ]);
        table.add_row(vec![
            "t_long_id".into(),
            status_badge_with_tier(ColorTier::TrueColor, "stopped"),
            "https://b.test".into(),
        ]);
        let rendered = table.render_with_tier(ColorTier::TrueColor);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 3);
        // Header + both data rows must have matching visible positions for the URL column.
        assert_eq!(visible_len(lines[1]), visible_len(lines[2]));
    }
}
