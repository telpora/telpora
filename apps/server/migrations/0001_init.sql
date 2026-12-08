-- Telpora Personal Server — Initial Single-Owner SQLite Schema
-- Strictly single-owner, single-node (WAL mode enabled at connection time).

CREATE TABLE IF NOT EXISTS owner (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    email TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_sessions_expires_at ON sessions (expires_at);

CREATE TABLE IF NOT EXISTS tokens (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'manual' CHECK (kind IN ('device', 'manual')),
    device_name TEXT,
    prefix TEXT NOT NULL DEFAULT 'tlp_srv_',
    token_hash TEXT NOT NULL UNIQUE,
    scopes_json TEXT NOT NULL,
    expires_at INTEGER,
    last_used_at INTEGER,
    revoked_at INTEGER,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_tokens_revoked_at ON tokens (revoked_at);

CREATE TABLE IF NOT EXISTS device_codes (
    device_code_hash TEXT PRIMARY KEY,
    user_code TEXT NOT NULL UNIQUE,
    client_name TEXT NOT NULL DEFAULT 'telpora-cli',
    scopes_json TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending', 'approved', 'denied', 'consumed')),
    minted_token TEXT,
    expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    approved_at INTEGER
);

CREATE INDEX IF NOT EXISTS idx_device_codes_expires_at ON device_codes (expires_at);

CREATE TABLE IF NOT EXISTS subdomains (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    policy_json TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS domains (
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL UNIQUE,
    verified_at INTEGER,
    policy_json TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS tcp_ports (
    id TEXT PRIMARY KEY,
    port INTEGER NOT NULL UNIQUE CHECK (port >= 1024 AND port <= 65535),
    policy_json TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
