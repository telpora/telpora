//! Telpora single-binary personal self-hosted server.

#[tokio::main]
async fn main() {
    let _version = telpora_edge::protocol_version();
}
