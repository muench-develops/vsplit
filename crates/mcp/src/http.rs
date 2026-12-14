//! Optional Streamable HTTP transport, reachable from this machine only.

use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;

use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;

use crate::Server;

/// URL path of the MCP endpoint.
pub const HTTP_PATH: &str = "/mcp";

/// Listener on 127.0.0.1; only the port is configurable (0 picks a free one).
pub async fn bind_loopback(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await
}

/// Serves `server` over Streamable HTTP on `listener`, which must be bound to a loopback address.
pub async fn serve_http(server: Server, listener: TcpListener) -> io::Result<()> {
    let addr = listener.local_addr()?;
    if !addr.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{addr} is not a loopback address"),
        ));
    }
    // An empty origin allowlist rejects every browser request; agents send no Origin header.
    let config = StreamableHttpServerConfig::default().enforce_origin_validation();
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    axum::serve(
        listener,
        axum::Router::new().nest_service(HTTP_PATH, service),
    )
    .await
}
