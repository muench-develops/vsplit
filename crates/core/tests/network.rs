use std::fs;
use std::path::{Path, PathBuf};

use vsplit_core::NetworkPolicy;

#[test]
fn offline_env_values_switch_networking_off() {
    for value in ["1", "true", "TRUE", "yes", "on"] {
        assert!(
            NetworkPolicy::from_env_value(Some(value)).offline,
            "{value}"
        );
    }
    for value in [None, Some(""), Some("0"), Some("false"), Some("off")] {
        assert!(!NetworkPolicy::from_env_value(value).offline, "{value:?}");
    }
}

#[test]
fn policy_never_allows_telemetry_crash_reports_or_uploads() {
    let policy = NetworkPolicy::from_env_value(None);
    assert!(!policy.telemetry && !policy.crash_reports && !policy.uploads);
}

#[test]
fn policy_serializes_for_mcp_clients() {
    let json = serde_json::to_value(NetworkPolicy::from_env_value(Some("1"))).unwrap();
    assert_eq!(json["offline"], true);
    assert_eq!(json["telemetry"], false);
    let online = serde_json::to_value(NetworkPolicy::from_env_value(None)).unwrap();
    assert!(online["network_use"].as_str().unwrap().contains("SHA-256"));
}

/// Collects every `.rs` file below `dir`.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn only_the_model_download_touches_the_network() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for krate in fs::read_dir(crates).unwrap() {
        let src = krate.unwrap().path().join("src");
        if src.is_dir() {
            rust_files(&src, &mut files);
        }
    }
    let allowed = [
        Path::new("core").join("src").join("download.rs"),
        // Inbound MCP server, bound to 127.0.0.1 only; it never connects out.
        Path::new("mcp").join("src").join("http.rs"),
    ];
    let markers = [
        "ureq",
        "reqwest",
        "hyper",
        "std::net",
        "TcpStream",
        "UdpSocket",
    ];

    let offenders: Vec<_> = files
        .iter()
        .filter(|f| !allowed.iter().any(|a| f.ends_with(a)))
        .filter(|f| {
            let code = fs::read_to_string(f).unwrap();
            markers.iter().any(|m| code.contains(m))
        })
        .collect();

    assert!(files.len() > 3, "source scan found too few files");
    assert!(
        offenders.is_empty(),
        "network code outside the allowed files: {offenders:?}"
    );
}
