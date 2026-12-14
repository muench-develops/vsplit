//! `npm run tauri build` must produce the Windows installers (MSI and NSIS).

#[test]
fn bundle_builds_msi_and_nsis_installers() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let bundle = &config["bundle"];
    assert_eq!(bundle["active"], true);
    let targets: Vec<&str> = bundle["targets"]
        .as_array()
        .expect("bundle.targets")
        .iter()
        .filter_map(|t| t.as_str())
        .collect();
    assert!(
        targets.contains(&"msi") && targets.contains(&"nsis"),
        "{targets:?}"
    );
}
