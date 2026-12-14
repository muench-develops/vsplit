# ADR-0004: MCP-first with rmcp

- Status: Accepted
- Date: 2026-12-12

## Context

AI agents should be able to use every function natively.

## Decision

Native MCP server with the official Rust SDK `rmcp`. Transport stdio by default, Streamable HTTP optional and only on 127.0.0.1. Every new capability comes first in `core` and as an MCP tool with a test, then in the CLI and UI.

## Consequences

- Agents (Claude, Pi, Foundry etc.) can use the splitter directly.
- The UI gets no function that is not also available via MCP.
