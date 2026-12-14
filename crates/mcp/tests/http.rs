use std::process::Stdio;

use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::StreamableHttpClientTransport;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::{Child, Command};
use vsplit_core::{CACHE_DIR_ENV, ModelCache, OFFLINE_ENV};
use vsplit_mcp::{AllowedDirs, Server, serve_http};

/// Starts `vsplit-mcp --http 0` and returns the process and the endpoint URL it announces.
async fn start_http() -> (Child, String) {
    let cache = std::env::temp_dir().join("vsplit-mcp-http");
    std::fs::create_dir_all(&cache).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_vsplit-mcp"))
        .args(["--http", "0"])
        .env(CACHE_DIR_ENV, &cache)
        .env(OFFLINE_ENV, "1")
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut line)
        .await
        .unwrap();
    let url = line.split_whitespace().last().unwrap().to_owned();
    (child, url)
}

#[tokio::test]
async fn http_flag_serves_list_models_on_loopback_only() {
    let (_child, url) = start_http().await;
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    assert!(url.ends_with("/mcp"), "{url}");

    let client = ().serve(StreamableHttpClientTransport::from_uri(url)).await.unwrap();
    let result = client
        .call_tool(CallToolRequestParams::new("list_models"))
        .await
        .unwrap();
    assert_eq!(
        result.structured_content.unwrap()["default"],
        "spleeter-2stems"
    );
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn http_rejects_requests_from_browser_pages() {
    let (_child, url) = start_http().await;
    let response = reqwest::Client::new()
        .post(url)
        .header("Origin", "https://evil.example")
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn serve_http_refuses_a_non_loopback_address() {
    let listener = TcpListener::bind("0.0.0.0:0").await.unwrap();
    let cache = ModelCache::new(std::env::temp_dir().join("vsplit-mcp-http-any"));
    let server = Server::new(cache, AllowedDirs::from_env());
    let err = serve_http(server, listener).await.unwrap_err();
    assert!(err.to_string().contains("loopback"), "{err}");
}
