//! Native MCP server of the vocal splitter: every `vsplit-core` function as a tool.

mod http;
mod paths;
mod server;

pub use http::{HTTP_PATH, bind_loopback, serve_http};
pub use paths::{ALLOWED_DIRS_ENV, AllowedDirs};
pub use server::{Runner, Server};
