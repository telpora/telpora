#!/usr/bin/env bash
set -euo pipefail

# Builds the embedded Preact Web Inspector SPA + the `telpora` CLI sidecar binary
# and stages it at `apps/desktop/src-tauri/binaries/telpora-<target-triple>` for Tauri `externalBin`.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

PROFILE="${1:-debug}"
if [[ "${PROFILE}" != "debug" && "${PROFILE}" != "release" ]]; then
  echo "Usage: $0 [debug|release]" >&2
  exit 1
fi

TRIPLE="${TARGET_TRIPLE:-$(rustc -vV | sed -n 's/^host: //p')}"
if [[ -z "${TRIPLE}" ]]; then
  echo "error: unable to detect rustc host target triple" >&2
  exit 1
fi

EXT=""
if [[ "${TRIPLE}" == *"windows"* ]]; then
  EXT=".exe"
fi

echo "==> Building @telpora/inspector embedded SPA..."
(cd "${ROOT_DIR}" && pnpm --filter @telpora/inspector run build)

echo "==> Building telpora CLI sidecar (${PROFILE}, ${TRIPLE})..."
if [[ "${PROFILE}" == "release" ]]; then
  (cd "${ROOT_DIR}" && cargo build -p telpora-cli --release)
  SRC_BIN="${ROOT_DIR}/target/release/telpora${EXT}"
else
  (cd "${ROOT_DIR}" && cargo build -p telpora-cli)
  SRC_BIN="${ROOT_DIR}/target/debug/telpora${EXT}"
fi

DEST_DIR="${ROOT_DIR}/apps/desktop/src-tauri/binaries"
DEST_BIN="${DEST_DIR}/telpora-${TRIPLE}${EXT}"
mkdir -p "${DEST_DIR}"
cp "${SRC_BIN}" "${DEST_BIN}"
chmod +x "${DEST_BIN}"

echo "==> Staged Desktop CLI sidecar at ${DEST_BIN}"
