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

HOST_TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
TRIPLE="${TARGET_TRIPLE:-${HOST_TRIPLE}}"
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
CARGO_ARGS=(-p telpora-cli)
if [[ "${PROFILE}" == "release" ]]; then
  CARGO_ARGS+=(--release --locked)
fi

if [[ -n "${TARGET_TRIPLE:-}" ]]; then
  CARGO_ARGS+=(--target "${TRIPLE}")
  SRC_BIN="${ROOT_DIR}/target/${TRIPLE}/${PROFILE}/telpora${EXT}"
else
  SRC_BIN="${ROOT_DIR}/target/${PROFILE}/telpora${EXT}"
fi

(cd "${ROOT_DIR}" && cargo build "${CARGO_ARGS[@]}")

DEST_DIR="${ROOT_DIR}/apps/desktop/src-tauri/binaries"
DEST_BIN="${DEST_DIR}/telpora-${TRIPLE}${EXT}"
mkdir -p "${DEST_DIR}"
cp "${SRC_BIN}" "${DEST_BIN}"
chmod +x "${DEST_BIN}"

echo "==> Staged Desktop CLI sidecar at ${DEST_BIN}"
