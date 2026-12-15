//! Single-owner SQLite storage layer (WAL mode, embedded migrations, constant-time token lookup).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use telpora_protocol::Policy;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Error;
use crate::auth::{Auth, DEVICE_CODE_TTL_SECS, SERVER_TOKEN_PREFIX, SESSION_TTL_SECS};

/// Singleton owner row (`CHECK (id = 1)`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Owner {
    pub email: String,
    pub password_hash: String,
    pub created_at: i64,
}

/// Persisted API token metadata (never includes raw plaintext secret).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenRecord {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub device_name: Option<String>,
    pub prefix: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<i64>,
    pub last_used_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub created_at: i64,
}

/// Verified API token returned during Bearer authentication.
#[derive(Debug, Clone)]
pub struct VerifiedToken {
    pub id: String,
    pub name: String,
    pub prefix: String,
    pub scopes: Vec<String>,
}

/// RFC 8628 device authorization state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceCodeStatus {
    Pending,
    Approved,
    Denied,
    Consumed,
}

impl DeviceCodeStatus {
    fn from_db(s: &str) -> Self {
        match s {
            "approved" => Self::Approved,
            "denied" => Self::Denied,
            "consumed" => Self::Consumed,
            _ => Self::Pending,
        }
    }
}

/// Persisted RFC 8628 device code record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCodeRecord {
    pub user_code: String,
    pub client_name: String,
    pub scopes: Vec<String>,
    pub status: DeviceCodeStatus,
    pub expires_at: i64,
    pub created_at: i64,
    pub approved_at: Option<i64>,
}

/// Outcome of polling `POST /api/v1/auth/device/poll`.
#[derive(Debug, Clone)]
pub enum DevicePollResult {
    Pending,
    Approved { token: String, scopes: Vec<String> },
    Denied,
    Expired,
}

/// Reserved subdomain record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubdomainRecord {
    pub id: String,
    pub name: String,
    pub policy: Option<Policy>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Custom domain record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DomainRecord {
    pub id: String,
    pub host: String,
    pub verified_at: Option<i64>,
    pub policy: Option<Policy>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Static TCP port record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TcpPortRecord {
    pub id: String,
    pub port: u16,
    pub policy: Option<Policy>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// SQLite repository for `telpora-server`.
#[derive(Debug, Clone)]
pub struct Storage {
    pool: SqlitePool,
}

impl Storage {
    /// Opens (or creates) the SQLite database at `path` in WAL mode and runs embedded migrations.
    pub async fn connect(path: &Path) -> Result<Self, Error> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(std::time::Duration::from_secs(5));

        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(opts)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;

        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(|e| Error::Storage(format!("migration failed: {e}")))?;

        Ok(Self { pool })
    }

    /// Returns current Unix timestamp in seconds.
    #[must_use]
    pub fn now_unix() -> i64 {
        OffsetDateTime::now_utc().unix_timestamp()
    }

    // -------------------------------------------------------------------------
    // Owner (strictly single-owner: CHECK (id = 1))
    // -------------------------------------------------------------------------

    pub async fn get_owner(&self) -> Result<Option<Owner>, Error> {
        let row = sqlx::query("SELECT email, password_hash, created_at FROM owner WHERE id = 1")
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;

        Ok(row.map(|r| Owner {
            email: r.get("email"),
            password_hash: r.get("password_hash"),
            created_at: r.get("created_at"),
        }))
    }

    /// Creates the singleton owner row. Rejects any attempt to create a second owner with `Conflict`.
    pub async fn create_owner(&self, email: &str, password_hash: &str) -> Result<Owner, Error> {
        let normalized = email.trim().to_ascii_lowercase();
        if normalized.is_empty() || !normalized.contains('@') {
            return Err(Error::BadRequest("valid email address is required".into()));
        }
        let now = Self::now_unix();
        let res = sqlx::query(
            "INSERT INTO owner (id, email, password_hash, created_at) VALUES (1, ?, ?, ?)",
        )
        .bind(&normalized)
        .bind(password_hash)
        .bind(now)
        .execute(&self.pool)
        .await;

        match res {
            Ok(_) => Ok(Owner {
                email: normalized,
                password_hash: password_hash.to_owned(),
                created_at: now,
            }),
            Err(sqlx::Error::Database(db_err)) if db_err.is_unique_violation() => Err(
                Error::Conflict("owner account is already initialized".into()),
            ),
            Err(e) => Err(Error::Storage(e.to_string())),
        }
    }

    // -------------------------------------------------------------------------
    // Web Panel Sessions
    // -------------------------------------------------------------------------

    pub async fn create_session(&self, token_hash: &str) -> Result<String, Error> {
        let id = Uuid::new_v4().to_string();
        let now = Self::now_unix();
        let expires_at = now + SESSION_TTL_SECS;
        sqlx::query(
            "INSERT INTO sessions (id, token_hash, expires_at, created_at, last_seen_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(token_hash)
        .bind(expires_at)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(id)
    }

    pub async fn verify_session(&self, raw_token: &str, auth: &Auth) -> Result<bool, Error> {
        let now = Self::now_unix();
        let hash = auth.hmac_hex(raw_token);
        let row = sqlx::query(
            "SELECT id, token_hash, expires_at FROM sessions WHERE token_hash = ? AND expires_at > ?",
        )
        .bind(&hash)
        .bind(now)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;

        let Some(row) = row else {
            return Ok(false);
        };
        let stored_hash: String = row.get("token_hash");
        if !auth.verify_hmac_hex(raw_token, &stored_hash) {
            return Ok(false);
        }
        let id: String = row.get("id");
        let _ = sqlx::query("UPDATE sessions SET last_seen_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await;
        Ok(true)
    }

    pub async fn delete_session(&self, raw_token: &str, auth: &Auth) -> Result<(), Error> {
        let hash = auth.hmac_hex(raw_token);
        sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
            .bind(hash)
            .execute(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Scoped API Tokens (`tlp_srv_`)
    // -------------------------------------------------------------------------

    pub async fn create_token(
        &self,
        name: &str,
        token_hash: &str,
        scopes: &[String],
        expires_at: Option<i64>,
    ) -> Result<TokenRecord, Error> {
        self.create_token_with_kind(name, "manual", None, token_hash, scopes, expires_at)
            .await
    }

    pub async fn create_token_with_kind(
        &self,
        name: &str,
        kind: &str,
        device_name: Option<&str>,
        token_hash: &str,
        scopes: &[String],
        expires_at: Option<i64>,
    ) -> Result<TokenRecord, Error> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::BadRequest("token name cannot be empty".into()));
        }
        let kind = if kind == "device" { "device" } else { "manual" };
        let clean_device = device_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let id = Uuid::new_v4().to_string();
        let now = Self::now_unix();
        let scopes_json =
            serde_json::to_string(scopes).map_err(|e| Error::Internal(e.to_string()))?;

        sqlx::query(
            "INSERT INTO tokens (id, name, kind, device_name, prefix, token_hash, scopes_json, expires_at, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(name)
        .bind(kind)
        .bind(&clean_device)
        .bind(SERVER_TOKEN_PREFIX)
        .bind(token_hash)
        .bind(&scopes_json)
        .bind(expires_at)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;

        Ok(TokenRecord {
            id,
            name: name.to_owned(),
            kind: kind.to_owned(),
            device_name: clean_device,
            prefix: SERVER_TOKEN_PREFIX.to_owned(),
            scopes: scopes.to_vec(),
            expires_at,
            last_used_at: None,
            revoked_at: None,
            created_at: now,
        })
    }

    pub async fn list_tokens(&self) -> Result<Vec<TokenRecord>, Error> {
        let rows = sqlx::query(
            "SELECT id, name, kind, device_name, prefix, scopes_json, expires_at, last_used_at, revoked_at, created_at FROM tokens ORDER BY created_at DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let scopes_json: String = r.get("scopes_json");
            let scopes: Vec<String> = serde_json::from_str(&scopes_json).unwrap_or_default();
            out.push(TokenRecord {
                id: r.get("id"),
                name: r.get("name"),
                kind: r.get("kind"),
                device_name: r.get("device_name"),
                prefix: r.get("prefix"),
                scopes,
                expires_at: r.get("expires_at"),
                last_used_at: r.get("last_used_at"),
                revoked_at: r.get("revoked_at"),
                created_at: r.get("created_at"),
            });
        }
        Ok(out)
    }

    pub async fn revoke_token(&self, id: &str) -> Result<bool, Error> {
        let now = Self::now_unix();
        let res =
            sqlx::query("UPDATE tokens SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL")
                .bind(now)
                .bind(id)
                .execute(&self.pool)
                .await
                .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn revoke_token_by_hash(&self, token_hash: &str) -> Result<bool, Error> {
        let now = Self::now_unix();
        let res = sqlx::query(
            "UPDATE tokens SET revoked_at = ? WHERE token_hash = ? AND revoked_at IS NULL",
        )
        .bind(now)
        .bind(token_hash)
        .execute(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    /// Verifies a raw `tlp_srv_` Bearer token using CRC32 + constant-time `HMAC-SHA256`.
    pub async fn verify_api_token(
        &self,
        raw_token: &str,
        auth: &Auth,
    ) -> Result<Option<VerifiedToken>, Error> {
        if !Auth::validate_server_token_format(raw_token) {
            return Ok(None);
        }
        let now = Self::now_unix();
        let digest = auth.hmac_hex(raw_token);
        let row = sqlx::query(
            "SELECT id, name, prefix, token_hash, scopes_json, expires_at, revoked_at FROM tokens WHERE token_hash = ?",
        )
        .bind(&digest)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;

        let Some(row) = row else {
            return Ok(None);
        };
        let stored_hash: String = row.get("token_hash");
        if !auth.verify_hmac_hex(raw_token, &stored_hash) {
            return Ok(None);
        }
        let revoked_at: Option<i64> = row.get("revoked_at");
        if revoked_at.is_some() {
            return Ok(None);
        }
        let expires_at: Option<i64> = row.get("expires_at");
        if expires_at.is_some_and(|exp| exp <= now) {
            return Ok(None);
        }

        let id: String = row.get("id");
        let _ = sqlx::query("UPDATE tokens SET last_used_at = ? WHERE id = ?")
            .bind(now)
            .bind(&id)
            .execute(&self.pool)
            .await;

        let scopes_json: String = row.get("scopes_json");
        let scopes: Vec<String> = serde_json::from_str(&scopes_json).unwrap_or_default();

        Ok(Some(VerifiedToken {
            id,
            name: row.get("name"),
            prefix: row.get("prefix"),
            scopes,
        }))
    }

    // -------------------------------------------------------------------------
    // RFC 8628 Device Flow
    // -------------------------------------------------------------------------

    pub async fn create_device_code(
        &self,
        device_code_hash: &str,
        user_code: &str,
        client_name: &str,
        scopes: &[String],
    ) -> Result<DeviceCodeRecord, Error> {
        let now = Self::now_unix();
        let expires_at = now + DEVICE_CODE_TTL_SECS;
        let scopes_json =
            serde_json::to_string(scopes).map_err(|e| Error::Internal(e.to_string()))?;

        sqlx::query(
            "INSERT INTO device_codes (device_code_hash, user_code, client_name, scopes_json, status, expires_at, created_at) VALUES (?, ?, ?, ?, 'pending', ?, ?)",
        )
        .bind(device_code_hash)
        .bind(user_code)
        .bind(client_name)
        .bind(&scopes_json)
        .bind(expires_at)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;

        Ok(DeviceCodeRecord {
            user_code: user_code.to_owned(),
            client_name: client_name.to_owned(),
            scopes: scopes.to_vec(),
            status: DeviceCodeStatus::Pending,
            expires_at,
            created_at: now,
            approved_at: None,
        })
    }

    pub async fn list_pending_device_codes(&self) -> Result<Vec<DeviceCodeRecord>, Error> {
        let now = Self::now_unix();
        let rows = sqlx::query(
            "SELECT user_code, client_name, scopes_json, status, expires_at, created_at, approved_at FROM device_codes WHERE status = 'pending' AND expires_at > ? ORDER BY created_at DESC",
        )
        .bind(now)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;

        Ok(rows
            .into_iter()
            .map(|r| {
                let scopes_json: String = r.get("scopes_json");
                let status: String = r.get("status");
                DeviceCodeRecord {
                    user_code: r.get("user_code"),
                    client_name: r.get("client_name"),
                    scopes: serde_json::from_str(&scopes_json).unwrap_or_default(),
                    status: DeviceCodeStatus::from_db(&status),
                    expires_at: r.get("expires_at"),
                    created_at: r.get("created_at"),
                    approved_at: r.get("approved_at"),
                }
            })
            .collect())
    }

    /// Approves a pending device code by `user_code`, minting a `tlp_srv_` token.
    pub async fn approve_device_code(
        &self,
        raw_user_code: &str,
        auth: &Auth,
    ) -> Result<TokenRecord, Error> {
        let user_code = Auth::normalize_user_code(raw_user_code);
        let now = Self::now_unix();
        let row = sqlx::query(
            "SELECT device_code_hash, client_name, scopes_json, status, expires_at FROM device_codes WHERE user_code = ?",
        )
        .bind(&user_code)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;

        let Some(row) = row else {
            return Err(Error::NotFound("device code not found".into()));
        };
        let status: String = row.get("status");
        let expires_at: i64 = row.get("expires_at");
        if status != "pending" || expires_at <= now {
            return Err(Error::BadRequest(
                "device code is expired or no longer pending".into(),
            ));
        }

        let device_code_hash: String = row.get("device_code_hash");
        let client_name: String = row.get("client_name");
        let scopes_json: String = row.get("scopes_json");
        let scopes: Vec<String> = serde_json::from_str(&scopes_json).unwrap_or_default();

        let (plaintext, token_hash) = auth.mint_server_token();
        let token_name = format!("{client_name} (device)");

        // Atomically transition pending -> approved AND insert the minted token in ONE SQLite
        // transaction so a polling client can never observe 'approved' before the token exists (`POST-M26`).
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;

        let updated = sqlx::query(
            "UPDATE device_codes SET status = 'approved', minted_token = ?, approved_at = ? WHERE device_code_hash = ? AND status = 'pending' AND expires_at > ?",
        )
        .bind(&plaintext)
        .bind(now)
        .bind(&device_code_hash)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;

        if updated.rows_affected() == 0 {
            return Err(Error::BadRequest(
                "device code is expired or already processed".into(),
            ));
        }

        let token_id = Uuid::new_v4().to_string();
        let scopes_encoded = serde_json::to_string(&scopes).unwrap_or_else(|_| "[]".into());
        let clean_device = Some(client_name.trim().to_owned()).filter(|s| !s.is_empty());
        sqlx::query(
            "INSERT INTO tokens (id, name, kind, device_name, prefix, token_hash, scopes_json, expires_at, created_at) VALUES (?, ?, 'device', ?, ?, ?, ?, NULL, ?)",
        )
        .bind(&token_id)
        .bind(&token_name)
        .bind(&clean_device)
        .bind(SERVER_TOKEN_PREFIX)
        .bind(&token_hash)
        .bind(&scopes_encoded)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;

        Ok(TokenRecord {
            id: token_id,
            name: token_name,
            kind: "device".into(),
            device_name: clean_device,
            prefix: SERVER_TOKEN_PREFIX.to_owned(),
            scopes,
            created_at: now,
            last_used_at: None,
            expires_at: None,
            revoked_at: None,
        })
    }

    /// Denies a pending device code.
    pub async fn deny_device_code(&self, raw_user_code: &str) -> Result<bool, Error> {
        let user_code = Auth::normalize_user_code(raw_user_code);
        let res = sqlx::query(
            "UPDATE device_codes SET status = 'denied', minted_token = NULL WHERE user_code = ? AND status = 'pending'",
        )
        .bind(&user_code)
        .execute(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    /// Polls a device code by raw `device_code`. Clears the minted token upon first delivery.
    pub async fn poll_device_code(
        &self,
        raw_device_code: &str,
        auth: &Auth,
    ) -> Result<DevicePollResult, Error> {
        let now = Self::now_unix();
        let hash = auth.hmac_hex(raw_device_code);
        let row = sqlx::query(
            "SELECT device_code_hash, scopes_json, status, minted_token, expires_at FROM device_codes WHERE device_code_hash = ?",
        )
        .bind(&hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;

        let Some(row) = row else {
            return Ok(DevicePollResult::Expired);
        };
        let stored_hash: String = row.get("device_code_hash");
        if !auth.verify_hmac_hex(raw_device_code, &stored_hash) {
            return Ok(DevicePollResult::Expired);
        }

        let expires_at: i64 = row.get("expires_at");
        if expires_at <= now {
            return Ok(DevicePollResult::Expired);
        }

        let status: String = row.get("status");
        match status.as_str() {
            "pending" => Ok(DevicePollResult::Pending),
            "denied" => Ok(DevicePollResult::Denied),
            "approved" => {
                let minted: Option<String> = row.get("minted_token");
                let scopes_json: String = row.get("scopes_json");
                let scopes: Vec<String> = serde_json::from_str(&scopes_json).unwrap_or_default();
                let Some(token) = minted else {
                    return Ok(DevicePollResult::Expired);
                };
                let consumed = sqlx::query(
                    "UPDATE device_codes SET status = 'consumed', minted_token = NULL WHERE device_code_hash = ? AND status = 'approved'",
                )
                .bind(&hash)
                .execute(&self.pool)
                .await
                .map_err(|e| Error::Storage(e.to_string()))?;
                if consumed.rows_affected() == 0 {
                    return Ok(DevicePollResult::Expired);
                }
                Ok(DevicePollResult::Approved { token, scopes })
            }
            _ => Ok(DevicePollResult::Expired),
        }
    }

    // -------------------------------------------------------------------------
    // Reserved Subdomains
    // -------------------------------------------------------------------------

    pub async fn list_subdomains(&self) -> Result<Vec<SubdomainRecord>, Error> {
        let rows = sqlx::query(
            "SELECT id, name, policy_json, created_at, updated_at FROM subdomains ORDER BY name ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_subdomain).collect())
    }

    pub async fn get_subdomain_by_name(
        &self,
        name: &str,
    ) -> Result<Option<SubdomainRecord>, Error> {
        let normalized = name.trim().to_ascii_lowercase();
        let row = sqlx::query(
            "SELECT id, name, policy_json, created_at, updated_at FROM subdomains WHERE name = ?",
        )
        .bind(&normalized)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(row.map(row_to_subdomain))
    }

    pub async fn create_subdomain(
        &self,
        name: &str,
        policy: Option<Policy>,
    ) -> Result<SubdomainRecord, Error> {
        let normalized = validate_subdomain_label(name)?;
        let id = Uuid::new_v4().to_string();
        let now = Self::now_unix();
        let policy_json = serialize_policy(&policy)?;

        let res = sqlx::query(
            "INSERT INTO subdomains (id, name, policy_json, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&normalized)
        .bind(&policy_json)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await;

        match res {
            Ok(_) => Ok(SubdomainRecord {
                id,
                name: normalized,
                policy,
                created_at: now,
                updated_at: now,
            }),
            Err(sqlx::Error::Database(db_err)) if db_err.is_unique_violation() => Err(
                Error::Conflict(format!("subdomain '{normalized}' already exists")),
            ),
            Err(e) => Err(Error::Storage(e.to_string())),
        }
    }

    pub async fn update_subdomain_policy(
        &self,
        id: &str,
        policy: Option<Policy>,
    ) -> Result<SubdomainRecord, Error> {
        let now = Self::now_unix();
        let policy_json = serialize_policy(&policy)?;
        let res = sqlx::query("UPDATE subdomains SET policy_json = ?, updated_at = ? WHERE id = ?")
            .bind(&policy_json)
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;

        if res.rows_affected() == 0 {
            return Err(Error::NotFound("subdomain not found".into()));
        }
        let row = sqlx::query(
            "SELECT id, name, policy_json, created_at, updated_at FROM subdomains WHERE id = ?",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(row_to_subdomain(row))
    }

    pub async fn delete_subdomain(&self, id: &str) -> Result<bool, Error> {
        let res = sqlx::query("DELETE FROM subdomains WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Custom Domains
    // -------------------------------------------------------------------------

    pub async fn list_domains(&self) -> Result<Vec<DomainRecord>, Error> {
        let rows = sqlx::query(
            "SELECT id, host, verified_at, policy_json, created_at, updated_at FROM domains ORDER BY host ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_domain).collect())
    }

    pub async fn get_domain_by_host(&self, host: &str) -> Result<Option<DomainRecord>, Error> {
        let normalized = normalize_host(host);
        let row = sqlx::query(
            "SELECT id, host, verified_at, policy_json, created_at, updated_at FROM domains WHERE host = ?",
        )
        .bind(&normalized)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(row.map(row_to_domain))
    }

    pub async fn create_domain(
        &self,
        host: &str,
        verified: bool,
        policy: Option<Policy>,
    ) -> Result<DomainRecord, Error> {
        let normalized = validate_domain_host(host)?;
        let id = Uuid::new_v4().to_string();
        let now = Self::now_unix();
        let verified_at = verified.then_some(now);
        let policy_json = serialize_policy(&policy)?;

        let res = sqlx::query(
            "INSERT INTO domains (id, host, verified_at, policy_json, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&normalized)
        .bind(verified_at)
        .bind(&policy_json)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await;

        match res {
            Ok(_) => Ok(DomainRecord {
                id,
                host: normalized,
                verified_at,
                policy,
                created_at: now,
                updated_at: now,
            }),
            Err(sqlx::Error::Database(db_err)) if db_err.is_unique_violation() => Err(
                Error::Conflict(format!("domain '{normalized}' already exists")),
            ),
            Err(e) => Err(Error::Storage(e.to_string())),
        }
    }

    pub async fn verify_domain(&self, id: &str) -> Result<DomainRecord, Error> {
        let now = Self::now_unix();
        let res = sqlx::query("UPDATE domains SET verified_at = ?, updated_at = ? WHERE id = ?")
            .bind(now)
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        if res.rows_affected() == 0 {
            return Err(Error::NotFound("domain not found".into()));
        }
        let row = sqlx::query(
            "SELECT id, host, verified_at, policy_json, created_at, updated_at FROM domains WHERE id = ?",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(row_to_domain(row))
    }

    pub async fn update_domain_policy(
        &self,
        id: &str,
        policy: Option<Policy>,
    ) -> Result<DomainRecord, Error> {
        let now = Self::now_unix();
        let policy_json = serialize_policy(&policy)?;
        let res = sqlx::query("UPDATE domains SET policy_json = ?, updated_at = ? WHERE id = ?")
            .bind(&policy_json)
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        if res.rows_affected() == 0 {
            return Err(Error::NotFound("domain not found".into()));
        }
        let row = sqlx::query(
            "SELECT id, host, verified_at, policy_json, created_at, updated_at FROM domains WHERE id = ?",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(row_to_domain(row))
    }

    pub async fn delete_domain(&self, id: &str) -> Result<bool, Error> {
        let res = sqlx::query("DELETE FROM domains WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Static TCP Ports
    // -------------------------------------------------------------------------

    pub async fn list_tcp_ports(&self) -> Result<Vec<TcpPortRecord>, Error> {
        let rows = sqlx::query(
            "SELECT id, port, policy_json, created_at, updated_at FROM tcp_ports ORDER BY port ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(rows.into_iter().map(row_to_tcp_port).collect())
    }

    pub async fn get_tcp_port(&self, port: u16) -> Result<Option<TcpPortRecord>, Error> {
        let row = sqlx::query(
            "SELECT id, port, policy_json, created_at, updated_at FROM tcp_ports WHERE port = ?",
        )
        .bind(i64::from(port))
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(row.map(row_to_tcp_port))
    }

    pub async fn create_tcp_port(
        &self,
        port: u16,
        policy: Option<Policy>,
    ) -> Result<TcpPortRecord, Error> {
        if port < 1024 {
            return Err(Error::BadRequest(
                "TCP port must be in range 1024..=65535".into(),
            ));
        }
        if telpora_edge::BLOCKED_SMTP_PORTS.contains(&port) {
            return Err(Error::BadRequest("SMTP ports are blocked".into()));
        }
        let id = Uuid::new_v4().to_string();
        let now = Self::now_unix();
        let policy_json = serialize_policy(&policy)?;

        let res = sqlx::query(
            "INSERT INTO tcp_ports (id, port, policy_json, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(i64::from(port))
        .bind(&policy_json)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await;

        match res {
            Ok(_) => Ok(TcpPortRecord {
                id,
                port,
                policy,
                created_at: now,
                updated_at: now,
            }),
            Err(sqlx::Error::Database(db_err)) if db_err.is_unique_violation() => Err(
                Error::Conflict(format!("TCP port {port} is already reserved")),
            ),
            Err(e) => Err(Error::Storage(e.to_string())),
        }
    }

    pub async fn update_tcp_port_policy(
        &self,
        id: &str,
        policy: Option<Policy>,
    ) -> Result<TcpPortRecord, Error> {
        let now = Self::now_unix();
        let policy_json = serialize_policy(&policy)?;
        let res = sqlx::query("UPDATE tcp_ports SET policy_json = ?, updated_at = ? WHERE id = ?")
            .bind(&policy_json)
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        if res.rows_affected() == 0 {
            return Err(Error::NotFound("TCP port not found".into()));
        }
        let row = sqlx::query(
            "SELECT id, port, policy_json, created_at, updated_at FROM tcp_ports WHERE id = ?",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(row_to_tcp_port(row))
    }

    pub async fn delete_tcp_port(&self, id: &str) -> Result<bool, Error> {
        let res = sqlx::query("DELETE FROM tcp_ports WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Key-Value Settings
    // -------------------------------------------------------------------------

    pub async fn get_setting(&self, key: &str) -> Result<Option<String>, Error> {
        let row = sqlx::query("SELECT value FROM settings WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(row.map(|r| r.get("value")))
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<(), Error> {
        let now = Self::now_unix();
        sqlx::query(
            "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(())
    }

    pub async fn list_settings(&self) -> Result<BTreeMap<String, String>, Error> {
        let rows = sqlx::query("SELECT key, value FROM settings ORDER BY key ASC")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        let mut out = BTreeMap::new();
        for r in rows {
            out.insert(r.get("key"), r.get("value"));
        }
        Ok(out)
    }
}

fn serialize_policy(policy: &Option<Policy>) -> Result<Option<String>, Error> {
    policy
        .as_ref()
        .map(|p| serde_json::to_string(p).map_err(|e| Error::Internal(e.to_string())))
        .transpose()
}

fn deserialize_policy(raw: Option<String>) -> Option<Policy> {
    raw.and_then(|s| serde_json::from_str(&s).ok())
}

fn row_to_subdomain(r: sqlx::sqlite::SqliteRow) -> SubdomainRecord {
    SubdomainRecord {
        id: r.get("id"),
        name: r.get("name"),
        policy: deserialize_policy(r.get("policy_json")),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    }
}

fn row_to_domain(r: sqlx::sqlite::SqliteRow) -> DomainRecord {
    DomainRecord {
        id: r.get("id"),
        host: r.get("host"),
        verified_at: r.get("verified_at"),
        policy: deserialize_policy(r.get("policy_json")),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    }
}

fn row_to_tcp_port(r: sqlx::sqlite::SqliteRow) -> TcpPortRecord {
    let port_i64: i64 = r.get("port");
    TcpPortRecord {
        id: r.get("id"),
        port: u16::try_from(port_i64).unwrap_or(0),
        policy: deserialize_policy(r.get("policy_json")),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    }
}

fn normalize_host(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

fn validate_subdomain_label(raw: &str) -> Result<String, Error> {
    let label = raw.trim().to_ascii_lowercase();
    if label.is_empty() || label.len() > 63 {
        return Err(Error::BadRequest(
            "subdomain must be between 1 and 63 characters".into(),
        ));
    }
    if label.starts_with('-') || label.ends_with('-') {
        return Err(Error::BadRequest(
            "subdomain cannot start or end with '-'".into(),
        ));
    }
    if !label
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(Error::BadRequest(
            "subdomain may only contain lowercase ASCII letters, digits, and '-'".into(),
        ));
    }
    Ok(label)
}

fn validate_domain_host(raw: &str) -> Result<String, Error> {
    let host = normalize_host(raw);
    if host.is_empty() || host.len() > 253 || !host.contains('.') {
        return Err(Error::BadRequest(
            "custom domain must be a valid FQDN (e.g. app.example.com)".into(),
        ));
    }
    for label in host.split('.') {
        validate_subdomain_label(label)?;
    }
    Ok(host)
}
