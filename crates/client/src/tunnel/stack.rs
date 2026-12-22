//! Compiles a validated [`ProjectConfig`] (`telpora.toml`) into wire [`RouteRequest`]s,
//! local [`TunnelRoutingMap`], and any embedded [`StaticServerHandle`]s.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use telpora_protocol::{Edition, RouteKind, RouteRequest};

use crate::static_server::{StaticServerHandle, StaticServerOptions, start_static_server};
use crate::tunnel::config::ProjectConfig;
use crate::tunnel::forwarder::{
    HostHeaderMode, LocalPathRoute, LocalTarget, TunnelRouteTable, TunnelRoutingMap,
    parse_header_pair,
};

/// Result of compiling a `telpora.toml` multi-stack project.
pub struct CompiledStack {
    pub routes: Vec<RouteRequest>,
    pub routing: TunnelRoutingMap,
    pub static_servers: Vec<StaticServerHandle>,
}

/// Compiles `project` relative to optional `base_dir`, failing fast if Cloud-only flags
/// are requested on a self-hosted `Edition::Server` profile.
pub async fn compile_project_stack(
    project: &ProjectConfig,
    edition: Edition,
    no_inbox_replay: bool,
    base_dir: Option<&Path>,
) -> Result<CompiledStack, String> {
    project.validate()?;

    let mut static_servers = Vec::new();
    let mut routes = Vec::with_capacity(project.tunnels.len());
    let mut routing = HashMap::new();

    for (key, cfg) in &project.tunnels {
        if edition == Edition::Server && cfg.policy.has_cloud_only_fields() {
            return Err(format!(
                "tunnels.{key}: cloud-only policy fields (email_auth / allow_presets) require a Telpora Cloud profile"
            ));
        }

        let public_policy = cfg.policy.to_public_policy()?;
        let cloud_extra = if edition == Edition::Cloud {
            cfg.policy
                .to_cloud_extra_json(cfg.replay_inbox && !no_inbox_replay)
        } else {
            None
        };

        if cfg.kind.trim().eq_ignore_ascii_case("tcp") {
            let local_target = Arc::new(
                LocalTarget::parse(&cfg.target, false)
                    .map_err(|e| format!("tunnels.{key}: {e}"))?,
            );
            routes.push(RouteRequest {
                id: key.clone(),
                kind: RouteKind::Tcp,
                subdomain: None,
                domain: None,
                port: cfg.port,
                target: local_target.connect_addr(),
                policy: public_policy,
                extra: cloud_extra,
            });
            routing.insert(
                key.clone(),
                TunnelRouteTable::single(format!("stack:{key}"), local_target),
            );
            continue;
        }

        // Resolve local static directory if target points to a directory on disk.
        let resolved_dir = {
            let p = Path::new(&cfg.target);
            if p.is_absolute() {
                p.to_path_buf()
            } else if let Some(base) = base_dir {
                base.join(p)
            } else {
                p.to_path_buf()
            }
        };

        let effective_target = if resolved_dir.is_dir() {
            let handle = start_static_server(StaticServerOptions {
                root: resolved_dir,
                spa: cfg.spa,
                dir_listing: cfg.dir_listing,
            })
            .await
            .map_err(|e| format!("tunnels.{key}: failed starting static server: {e}"))?;
            let url = handle.local_url();
            static_servers.push(handle);
            url
        } else if crate::looks_like_filesystem_path(&cfg.target) {
            return Err(format!(
                "tunnels.{key}: static folder '{}' does not exist",
                resolved_dir.display()
            ));
        } else {
            cfg.target.clone()
        };

        let mut req_headers = Vec::new();
        for (hk, hv) in &cfg.headers.request_set {
            req_headers.push(
                parse_header_pair(&format!("{hk}: {hv}"))
                    .map_err(|e| format!("tunnels.{key}: {e}"))?,
            );
        }
        let mut resp_headers = Vec::new();
        for (hk, hv) in &cfg.headers.response_set {
            resp_headers.push(
                parse_header_pair(&format!("{hk}: {hv}"))
                    .map_err(|e| format!("tunnels.{key}: {e}"))?,
            );
        }

        let host_header = HostHeaderMode::parse(cfg.host_header.as_deref());
        let explicit_host_header = cfg
            .host_header
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let effective_proxy =
            crate::tunnel::config::ProxyConfig::resolve(&project.proxy, cfg.proxy.as_ref(), None);
        let mut parsed_default = LocalTarget::parse_with_proxy(
            &effective_target,
            host_header.clone(),
            explicit_host_header,
            req_headers.clone(),
            resp_headers.clone(),
            cfg.prevent_cors,
            effective_proxy.clone(),
        )
        .map_err(|e| format!("tunnels.{key}: {e}"))?;
        parsed_default.probe_local_https_if_auto().await;
        let default_target = Arc::new(parsed_default);

        let mut path_routes = Vec::new();
        for (idx, r) in cfg.routes.iter().enumerate() {
            let mut parsed_rt = LocalTarget::parse_with_proxy(
                &r.target,
                host_header.clone(),
                explicit_host_header,
                req_headers.clone(),
                resp_headers.clone(),
                cfg.prevent_cors,
                effective_proxy.clone(),
            )
            .map_err(|e| format!("tunnels.{key}.routes[{idx}]: {e}"))?;
            parsed_rt.probe_local_https_if_auto().await;
            let rt_target = Arc::new(parsed_rt);
            path_routes.push(LocalPathRoute {
                prefix: r.prefix.trim().to_owned(),
                target: rt_target,
            });
        }

        routes.push(RouteRequest {
            id: key.clone(),
            kind: RouteKind::Http,
            subdomain: cfg.subdomain.clone(),
            domain: cfg.domain.clone(),
            port: None,
            target: default_target.connect_addr(),
            policy: public_policy,
            extra: cloud_extra,
        });
        routing.insert(
            key.clone(),
            TunnelRouteTable {
                scope_key: format!("stack:{key}"),
                default_target,
                path_routes,
                tunnel_id: format!("stack:{key}"),
                cwd: base_dir.map(|p| p.display().to_string()),
                warning_sink: None,
            },
        );
    }

    Ok(CompiledStack {
        routes,
        routing,
        static_servers,
    })
}
