//! Telpora CLI entrypoint.

#[tokio::main]
async fn main() {
    let _version = telpora_client::protocol_version();
}
