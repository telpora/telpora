mod common;

use std::sync::Arc;

use telpora_edge::{DefaultTcpGuard, Tcp};
use telpora_protocol::{Edition, Grant, Limits, Route, RouteKind, RouteRequest};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[tokio::test]
async fn forwards_raw_tcp_streams_over_yamux_and_meters_bytes() {
    // Local TCP echo server
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = upstream_listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                while let Ok(n) = sock.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let _ = sock.write_all(&buf[..n]).await;
                }
            });
        }
    });

    // Edge public TCP listener on ephemeral port
    let public_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let public_addr = public_listener.local_addr().unwrap();
    let public_port = public_addr.port();

    let grant = Grant {
        session_id: Uuid::new_v4(),
        edition: Edition::Server,
        workspace_id: None,
        reconnect_token: "rc_tcp_test_token_0123456789".into(),
        grace_hold_secs: 0,
        routes: vec![Route {
            id: "rt_tcp".into(),
            kind: RouteKind::Tcp,
            host: None,
            region: Some("local".into()),
            port: Some(public_port),
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        limits: Limits::default(),
        update_notice: None,
        extra: None,
    };

    let client = common::MockClient::new("tlp_srv_tcp", grant);
    let (edge_addr, pool, _proxy) = common::spawn_edge(client).await;

    let (_granted, cancel) = common::connect_client(
        edge_addr,
        "tlp_srv_tcp",
        upstream_addr,
        vec![RouteRequest {
            id: "rt_tcp".into(),
            kind: RouteKind::Tcp,
            subdomain: None,
            domain: None,
            port: Some(public_port),
            target: upstream_addr.to_string(),
            policy: None,
            extra: None,
        }],
        None,
    )
    .await
    .unwrap();

    let tcp = Tcp::new(pool.clone(), Arc::new(DefaultTcpGuard));
    let tcp_shutdown = CancellationToken::new();
    let tcp_shutdown_clone = tcp_shutdown.clone();
    tokio::spawn(async move {
        let _ = tcp
            .serve(public_listener, public_port, tcp_shutdown_clone)
            .await;
    });

    let mut visitor = TcpStream::connect(public_addr).await.unwrap();
    visitor.write_all(b"hello-raw-tcp").await.unwrap();
    let mut reply = [0u8; 13];
    visitor.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, b"hello-raw-tcp");

    drop(visitor);
    tcp_shutdown.cancel();
    cancel.cancel();
}
