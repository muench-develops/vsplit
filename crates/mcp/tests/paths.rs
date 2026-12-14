use std::path::PathBuf;

use vsplit_mcp::AllowedDirs;

#[test]
fn only_existing_paths_inside_allowed_directories_pass() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mcp-paths");
    let (allowed, outside) = (root.join("allowed"), root.join("outside"));
    std::fs::create_dir_all(allowed.join("sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let dirs = AllowedDirs::new([allowed.clone(), root.join("missing")]);

    assert!(dirs.check(&allowed).is_ok());
    assert_eq!(
        dirs.check(&allowed.join("sub").join("..")).unwrap(),
        allowed.canonicalize().unwrap()
    );
    assert!(dirs.check(&outside).is_err());
    assert!(dirs.check(&allowed.join("..").join("outside")).is_err());
    assert!(dirs.check(&allowed.join("missing.wav")).is_err());
    assert!(AllowedDirs::default().check(&allowed).is_err());
}
