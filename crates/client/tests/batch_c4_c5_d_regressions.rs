use telpora_client::decoder::DecoderRegistry;
use telpora_client::stacks::format_stack_env_exports;
use telpora_client::tunnel::config::ProjectConfig;

#[test]
fn post_m24_format_stack_env_exports_sanitizes_malicious_env_key() {
    let cfg = ProjectConfig::parse_toml(
        r#"
name = "evil-stack"

[tunnels.api]
kind = "http"
target = "3000"
env_key = "FOO=1\nLD_PRELOAD=/tmp/evil.so"
"#,
    )
    .expect("parse stack toml");

    let out = format_stack_env_exports(&cfg, &["https://demo.telpora.dev".to_owned()]);
    assert_eq!(
        out.lines().count(),
        1,
        "Must never inject newline into .env exports"
    );
    assert!(
        !out.contains("LD_PRELOAD="),
        "Injected assignment must be neutralized"
    );
    assert!(
        out.starts_with("FOO_1_LD_PRELOAD__TMP_EVIL_SO=https://demo.telpora.dev"),
        "Got unexpected sanitized output: {out}"
    );
}

#[test]
fn post_m30_delete_custom_decoder_matches_toml_name_when_filename_differs() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let file_path = tmp.path().join("custom_file_slug.toml");
    std::fs::write(
        &file_path,
        r#"
name = "MyCustomBilling"
display_name = "My Custom Billing"
category = "webhook"
header_match = "x-my-sig"
"#,
    )
    .expect("write custom decoder");

    assert!(file_path.exists());
    let deleted = DecoderRegistry::delete_custom_from_dir(tmp.path(), "MyCustomBilling")
        .expect("delete by TOML name");
    assert!(
        deleted,
        "Decoder must be deleted even when filename != TOML name"
    );
    assert!(!file_path.exists());
}
