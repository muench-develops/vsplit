# ADR-0008: Model download with ureq, native-tls and cache

- Status: Accepted
- Date: 2026-12-12

## Context

Models are downloaded at runtime over HTTPS (ADR-0005). The obvious TLS stacks bring licenses that are not approved in ADR-0002: `rustls` with `ring` or `aws-lc-rs` (ISC), `webpki-roots` or `webpki-root-certs` (CDLA-Permissive-2.0). The `bzip2` crate uses `libbz2-rs-sys` (license bzip2-1.0.6).

## Decision

- HTTP client `ureq` (MIT/Apache-2.0) with `native-tls` and the root certificates of the operating system (Windows: SChannel). No embedded certificate lists.
- Unpacking `.tar.bz2` with `tar` and the pure Rust decoder `bzip2-rs` (MIT/Apache-2.0).
- `ModelCache` downloads to `<cache>/<id>.part`, verifies SHA-256 while streaming, unpacks to `<id>.staging` and renames to `<id>/` only after success. A `.sha256` file in the model folder marks the installation; if the checksum in the manifest changes, the model is downloaded again.
- Default folder via `directories` (`ProjectDirs`, cache directory, subfolder `models`). Offline mode uses installed models only.
- HTTPS only; plain HTTP exclusively to `127.0.0.1` (tests).

## Consequences

- No license exceptions needed in `deny.toml`.
- On Linux, OpenSSL (`libssl-dev`) is needed to build.
- Concurrent installation of the same model by two processes is not guarded.
