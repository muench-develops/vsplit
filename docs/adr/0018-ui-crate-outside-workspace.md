# ADR-0018: UI crate outside the Cargo workspace

- Status: Accepted
- Date: 2026-12-12

## Context

The Tauri app (ADR-0007) lives under `ui/`, its Rust part under `ui/src-tauri`. To compile, Tauri needs a built frontend (`ui/dist`) and on Linux the WebView system libraries (WebKitGTK). As a workspace member, `cargo build --workspace` and `cargo test --workspace` for core, MCP and CLI would depend on it and take considerably longer.

## Decision

- `ui/src-tauri` is a separate Cargo package with its own `Cargo.lock`; the workspace excludes it via `exclude`.
- It depends on `crates/core` by path and contains only thin Tauri commands. Their logic lives in `commands.rs` without Tauri types and is tested there directly.
- It is checked separately: `cargo test|clippy|fmt --manifest-path ui/src-tauri/Cargo.toml`, `cargo deny --manifest-path ui/src-tauri/Cargo.toml --config deny.toml check`, plus `npm test` and `npm run build` in `ui/` (CI job `ui`).

## Consequences

- core, MCP and CLI continue to build and test without Node and WebView.
- Dependencies of core are resolved twice (two lockfiles); version drift shows up in the UI build.
- UI capabilities stay MCP-first: new functions are created in core and as an MCP tool, the UI only calls core.
