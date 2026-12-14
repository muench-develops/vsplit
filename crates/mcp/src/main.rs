use std::process::ExitCode;

use rmcp::ServiceExt;
use rmcp::transport::stdio;
use vsplit_core::{ModelCache, NetworkPolicy};
use vsplit_mcp::{AllowedDirs, HTTP_PATH, Server, bind_loopback, serve_http};

const USAGE: &str =
    "usage: vsplit-mcp [--version | --http <port>]  (without arguments: MCP server on stdio)";

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] => run(serve_stdio).await,
        ["--version"] => {
            println!("vsplit-mcp {}", vsplit_core::VERSION);
            ExitCode::SUCCESS
        }
        ["--http", port] => match port.parse::<u16>() {
            Ok(port) => run(|server| serve_loopback(server, port)).await,
            Err(_) => usage(),
        },
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

async fn run<F: Future<Output = Result<(), String>>>(serve: impl FnOnce(Server) -> F) -> ExitCode {
    let Some(root) = ModelCache::default_root() else {
        eprintln!("vsplit-mcp: no cache directory found; set VSPLIT_CACHE_DIR");
        return ExitCode::FAILURE;
    };
    let cache = ModelCache::new(root).with_policy(&NetworkPolicy::from_env());
    match serve(Server::new(cache, AllowedDirs::from_env())).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vsplit-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn serve_stdio(server: Server) -> Result<(), String> {
    let service = server.serve(stdio()).await.map_err(|e| e.to_string())?;
    service.waiting().await.map(drop).map_err(|e| e.to_string())
}

async fn serve_loopback(server: Server, port: u16) -> Result<(), String> {
    let listener = bind_loopback(port).await.map_err(|e| e.to_string())?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    eprintln!("vsplit-mcp: listening on http://{addr}{HTTP_PATH}");
    serve_http(server, listener)
        .await
        .map_err(|e| e.to_string())
}
