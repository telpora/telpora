[![M8ven Score](https://m8ven.ai/badge/mcp/telpora-telpora-g2u7gp?v=869b9c0b67bd37c8c8590ab5636410ec)](https://m8ven.ai/mcp/telpora-telpora-g2u7gp?s=readme)


# Telpora

Fast, self-hostable tunneling server, CLI, local web inspector, and desktop workbench written in Rust.

## Overview

Telpora exposes local HTTP, WebSocket, SSE, and TCP services over a single multiplexed WSS + Yamux connection. This repository contains the open-source core, personal self-hosted server, and end-user clients:

- `crates/protocol` — Wire framing, Yamux stream headers, capabilities, and policy types.
- `crates/edge` — Library-first proxy building blocks (`Pool`, `Proxy`, `Tcp`) with pluggable `Store`, `Client`, and `Fallback` traits.
- `crates/client` — Shared tunnel client engine, OS keychain profiles, local inspector engine, and webhook decoders.
- `apps/server` — Single-binary personal self-hosted server (`SQLite` + in-memory state, tri-mode TLS, embedded web panel).
- `apps/cli` — `telpora` CLI binary with embedded `inspector` and local `telpora mcp` server.
- `apps/inspector` — Embedded Preact + Tailwind CSS local request inspector SPA.
- `apps/desktop` — Cross-platform Tauri v2 desktop application.
- `packages/ui` & `packages/shared` — Shared Base UI components and TypeScript contracts.

Looking for managed multi-region infrastructure, team workspaces, offline webhook capture, or client preview gates? Visit [telpora.com](https://telpora.com).

## Repository Layout

```text
selfhosted/
├── crates/{protocol,edge,client}
├── packages/{shared,ui}
├── apps/{cli,inspector,desktop,server}
├── infra/server
├── docs/brand
└── scripts/check.sh
```

## Development

```bash
cargo test --workspace
./scripts/check.sh
```

## License

Licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)**. See [LICENSE.md](./LICENSE.md) for the full text.
