use telpora_server::App;
use telpora_server::config::Config;

#[tokio::test]
async fn post_m26_and_m27_device_approval_is_atomic_and_ephemeral_slots_persist_across_restart() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let cfg1 = Config {
        data_dir: tmp.path().to_path_buf(),
        base_domain: "test.local".into(),
        ephemeral_slots: 16,
        ..Config::default()
    };

    let srv1 = App::build(cfg1).await.expect("start server 1");
    assert_eq!(srv1.bridge.slots().max_slots(), 16);

    // Persist updated ephemeral_slots setting to SQLite
    srv1.storage
        .set_setting("ephemeral_slots", "48")
        .await
        .expect("save ephemeral_slots");

    // POST-M26: approve_device_code commits BOTH 'approved' and the live token atomically
    let initiated = srv1
        .storage
        .create_device_code(
            "hash_device_atomic_1",
            "ABCD-EFGH",
            "cli-test",
            &["tunnel:http".into()],
        )
        .await
        .expect("create device code");
    let token_rec = srv1
        .storage
        .approve_device_code(&initiated.user_code, &srv1.auth)
        .await
        .expect("approve device code");
    let tokens = srv1.storage.list_tokens().await.expect("list tokens");
    assert!(
        tokens.iter().any(|t| t.id == token_rec.id),
        "Approved device code token must exist immediately in tokens table"
    );

    drop(srv1);

    // POST-M27: Restarting App must restore ephemeral_slots=48 from SQLite
    let cfg2 = Config {
        data_dir: tmp.path().to_path_buf(),
        base_domain: "test.local".into(),
        ephemeral_slots: 16,
        ..Config::default()
    };
    let srv2 = App::build(cfg2).await.expect("start server 2");
    assert_eq!(
        srv2.bridge.slots().max_slots(),
        48,
        "Persisted ephemeral_slots must survive server restart"
    );
}
