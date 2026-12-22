//! Telpora CLI (`telpora`) binary library modules: daemon-backed CLI commands,
//! embedded Inspector SPA, and local `stdio`/HTTP JSON-RPC 2.0 MCP server.

pub mod ai_cmd;
pub mod cli;
pub mod daemon_cmd;
pub mod embed;
pub mod mcp;
pub mod stack_cmd;
pub mod ui;
