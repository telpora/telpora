#!/usr/bin/env bash
set -euo pipefail

# Telpora Selfhosted Local Preflight Runner
# Keeps daily verification fast (~30-60s) while enabling cross-OS verification
# for macOS Intel, Windows MSVC, Linux musl, and optional Ubuntu WebKit Docker.

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
for keg_dir in /opt/homebrew/opt/llvm/bin /opt/homebrew/opt/llvm@*/bin /opt/homebrew/opt/lld/bin /opt/homebrew/opt/lld@*/bin; do
  if [[ -d "$keg_dir" ]]; then
    export PATH="$keg_dir:$PATH"
  fi
done

DO_FAST=1
DO_CROSS=0
DO_LINUX=0
DO_BUILD=0
REBUILD_LINUX_IMAGE=0

usage() {
  cat <<'EOF'
Usage: ./scripts/preflight.sh [options]

Modes (composable):
  (default)             Fast host gate: repo hygiene, frontends, fmt, clippy, workspace + desktop tests
  --cross               Also check x86_64-apple-darwin, x86_64-pc-windows-msvc (cargo-xwin),
                        and Linux static musl builds (cargo-zigbuild)
  --linux               Also run Ubuntu Linux container check (webkit2gtk-4.1 + appstreamcli + tests)
  --build               Build macOS desktop bundle + release CLI binaries for macOS, Windows, and Linux
  --skip-fast           Skip the default host test/build suite (useful when re-running --cross/--linux only)
  --rebuild-linux-image Force rebuild of the cached local Ubuntu Docker preflight image
  -h, --help            Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --fast)
      DO_FAST=1
      ;;
    --cross)
      DO_CROSS=1
      ;;
    --linux)
      DO_LINUX=1
      ;;
    --build)
      DO_BUILD=1
      ;;
    --skip-fast)
      DO_FAST=0
      ;;
    --rebuild-linux-image)
      REBUILD_LINUX_IMAGE=1
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
  shift
done

RESULTS=()
OVERALL_START="$(date +%s)"

step() {
  local label="$1"
  shift
  local start end elapsed
  echo ""
  echo "==> ${label}"
  start="$(date +%s)"
  "$@"
  end="$(date +%s)"
  elapsed=$((end - start))
  RESULTS+=("$(printf '%-48s %4ss' "$label" "$elapsed")")
}

ensure_embedded_assets() {
  if [[ ! -d "$ROOT/apps/inspector/dist" ]]; then
    pnpm --filter @telpora/inspector run build
  fi
  if [[ ! -d "$ROOT/apps/server/web/dist" ]]; then
    pnpm --filter @telpora/server-web run build
  fi
  if [[ ! -d "$ROOT/apps/desktop/dist" ]]; then
    pnpm --filter @telpora/desktop run build
  fi
}

check_fast() {
  step "Repository hygiene (./scripts/check.sh)" ./scripts/check.sh
  step "pnpm lockfile verification" bash -c 'pnpm install --frozen-lockfile --offline >/dev/null 2>&1 || pnpm install --frozen-lockfile'
  step "Frontend @telpora/ui typecheck" pnpm --filter @telpora/ui run types:check
  step "Frontend @telpora/inspector typecheck & build" bash -c 'pnpm --filter @telpora/inspector run types:check && pnpm --filter @telpora/inspector run build'
  step "Frontend @telpora/server-web typecheck & build" bash -c 'pnpm --filter @telpora/server-web run types:check && pnpm --filter @telpora/server-web run build'
  step "Frontend @telpora/desktop typecheck & build" bash -c 'pnpm --filter @telpora/desktop run types:check && pnpm --filter @telpora/desktop run build'
  step "Rust workspace fmt/clippy/test" bash -c 'cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace'
  step "Desktop crate fmt" cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
  step "Desktop crate clippy/test" env TAURI_CONFIG='{"app":{"macOSPrivateApi":true},"bundle":{"externalBin":[]}}' bash -c 'cd apps/desktop/src-tauri && cargo clippy --all-targets -- -D warnings && cargo test'

  if [[ -x "$ROOT/../managed/scripts/check.sh" ]]; then
    step "Managed repository hygiene" bash -c 'cd ../managed && ./scripts/check.sh'
  fi
}

require_cross_tools() {
  local missing=()
  local targets
  targets="$(rustup target list --installed)"

  for tgt in x86_64-apple-darwin x86_64-pc-windows-msvc x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
    if ! grep -qx "$tgt" <<<"$targets"; then
      missing+=("rustup target add $tgt")
    fi
  done

  command -v cargo-xwin >/dev/null 2>&1 || missing+=("cargo install --locked cargo-xwin")
  command -v cargo-zigbuild >/dev/null 2>&1 || missing+=("brew install cargo-zigbuild")
  command -v zig >/dev/null 2>&1 || missing+=("brew install zig")
  command -v lld-link >/dev/null 2>&1 || missing+=("brew install llvm")

  if [[ "${#missing[@]}" -gt 0 ]]; then
    echo "error: missing required cross-compile tools:" >&2
    printf '  %s\n' "${missing[@]}" >&2
    exit 1
  fi
}

check_cross() {
  require_cross_tools
  ensure_embedded_assets

  step "macOS Intel clippy (workspace)" cargo clippy --workspace --all-targets --target x86_64-apple-darwin -- -D warnings
  step "macOS Intel clippy (desktop)" env TAURI_CONFIG='{"app":{"macOSPrivateApi":true},"bundle":{"externalBin":[]}}' cargo clippy --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets --target x86_64-apple-darwin -- -D warnings

  step "Windows MSVC clippy (workspace)" cargo xwin clippy --workspace --all-targets --target x86_64-pc-windows-msvc -- -D warnings
  step "Windows MSVC clippy (desktop)" env TAURI_CONFIG='{"app":{"macOSPrivateApi":true},"bundle":{"externalBin":[]}}' cargo xwin clippy --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets --target x86_64-pc-windows-msvc -- -D warnings

  step "Linux x64 musl CLI & server zigbuild" cargo zigbuild -p telpora-cli -p telpora-server --bins --target x86_64-unknown-linux-musl
  step "Linux arm64 musl CLI & server zigbuild" cargo zigbuild -p telpora-cli -p telpora-server --bins --target aarch64-unknown-linux-musl
}

ensure_linux_image() {
  local arch="${PREFLIGHT_LINUX_ARCH:-}"
  if [[ -z "$arch" ]]; then
    if [[ "$(uname -m)" == "arm64" ]]; then
      arch="linux/arm64"
    else
      arch="linux/amd64"
    fi
  fi

  if [[ "$REBUILD_LINUX_IMAGE" -eq 1 ]] || ! docker image inspect telpora-linux-preflight:local >/dev/null 2>&1; then
    echo "==> Building cached Ubuntu Linux preflight image (${arch}, one-time setup)..."
    docker build --platform "$arch" -t telpora-linux-preflight:local - <<'EOF'
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates curl git build-essential pkg-config libssl-dev \
    libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf appstream \
  && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --component rustfmt,clippy
ENV PATH="/root/.cargo/bin:${PATH}"
WORKDIR /work
EOF
  fi
}

check_linux_docker() {
  if ! command -v docker >/dev/null 2>&1 || ! docker info >/dev/null 2>&1; then
    echo "error: Docker daemon is not running. Start Docker Desktop first, then re-run with --linux." >&2
    exit 1
  fi

  ensure_embedded_assets
  step "Ubuntu Docker image ready" ensure_linux_image

  local arch="${PREFLIGHT_LINUX_ARCH:-}"
  if [[ -z "$arch" ]]; then
    arch="$([[ "$(uname -m)" == "arm64" ]] && echo "linux/arm64" || echo "linux/amd64")"
  fi

  step "Ubuntu Linux AppStream, workspace tests & WebKit desktop clippy" \
    docker run --rm --platform "$arch" \
      -v "$ROOT:/work" \
      -v telpora-linux-cargo-registry:/root/.cargo/registry \
      -v telpora-linux-cargo-git:/root/.cargo/git \
      -v telpora-linux-target:/tmp/telpora-target \
      -e CARGO_TARGET_DIR=/tmp/telpora-target \
      -e TAURI_CONFIG='{"app":{"macOSPrivateApi":true},"bundle":{"externalBin":[]}}' \
      telpora-linux-preflight:local \
      bash -lc '
        set -euo pipefail
        appstreamcli validate --no-net apps/desktop/src-tauri/linux/com.telpora.desktop.metainfo.xml
        cargo clippy --workspace --all-targets -- -D warnings
        cargo test --workspace
        (cd apps/desktop/src-tauri && cargo clippy --all-targets -- -D warnings)
      '
}

build_artifacts() {
  ensure_embedded_assets

  step "Build host CLI sidecar & macOS desktop bundle" bash -c '
    ./scripts/build-sidecar.sh release
    pnpm --dir apps/desktop exec tauri build
  '

  if command -v cargo-xwin >/dev/null 2>&1 && command -v lld-link >/dev/null 2>&1; then
    step "Cross-build Windows x64 CLI (telpora.exe)" \
      cargo xwin build --release --locked --target x86_64-pc-windows-msvc --bin telpora
  fi

  if command -v cargo-zigbuild >/dev/null 2>&1 && command -v zig >/dev/null 2>&1; then
    step "Cross-build Linux x64 musl CLI (telpora)" \
      cargo zigbuild --release --locked --target x86_64-unknown-linux-musl --bin telpora
  fi
}

if [[ "$DO_FAST" -eq 1 ]]; then
  check_fast
fi
if [[ "$DO_CROSS" -eq 1 ]]; then
  check_cross
fi
if [[ "$DO_LINUX" -eq 1 ]]; then
  check_linux_docker
fi
if [[ "$DO_BUILD" -eq 1 ]]; then
  build_artifacts
fi

OVERALL_END="$(date +%s)"
echo ""
echo "==================== Preflight Summary ($((OVERALL_END - OVERALL_START))s total) ===================="
for line in "${RESULTS[@]}"; do
  echo "  [OK] $line"
done
echo "================================================================================"
