#[test]
fn version_matches_package_version() {
    assert_eq!(vsplit_core::VERSION, env!("CARGO_PKG_VERSION"));
}
