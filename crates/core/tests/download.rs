use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use sha2::{Digest, Sha256};
use vsplit_core::{
    Error, Estimate, ModelCache, ModelId, ModelInfo, NetworkPolicy, Registry, SampleRate, Stem,
};

const ARCHIVE: &[u8] = include_bytes!("fixtures/tiny-model.tar.bz2");
const ARCHIVE_SHA256: &str = "904cb2f165e12237ada360a395ece88e6ec95bd5482ead65b15fa41821193767";

/// Serves `body` over plain HTTP on loopback and counts the requests.
fn serve(body: &'static [u8]) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            counter.fetch_add(1, Ordering::SeqCst);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
        }
    });
    (format!("http://{addr}"), hits)
}

fn model(url: String, sha256: &str) -> ModelInfo {
    ModelInfo {
        id: ModelId::new("tiny").unwrap(),
        name: "Tiny".into(),
        stems: vec![Stem::Vocals],
        sample_rate: SampleRate::new(44_100).unwrap(),
        bandwidth_hz: 22_050,
        url: Some(url),
        sha256: sha256.into(),
        license: "MIT".into(),
        commercial_use: true,
        requires_license_acceptance: false,
        license_note: None,
        strengths: "tiny".into(),
        weaknesses: "unknown".into(),
        sources: vec!["https://example.org/tiny".into()],
        realtime_factor: Estimate::Unknown,
        memory_mb: Estimate::Unknown,
        vram_mb: Estimate::Unknown,
        stft: None,
    }
}

fn cache_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn installs_archive_with_matching_checksum_and_reports_progress() {
    let (base, _) = serve(ARCHIVE);
    let cache = ModelCache::new(cache_dir("dl-ok"));
    let mut last = (0, None);

    let dir = cache
        .install(
            &model(format!("{base}/tiny.tar.bz2"), ARCHIVE_SHA256),
            |done, total| last = (done, total),
        )
        .unwrap();

    let len = ARCHIVE.len() as u64;
    assert_eq!(last, (len, Some(len)));
    let weights = std::fs::read_to_string(dir.join("tiny-model/model.onnx")).unwrap();
    assert_eq!(weights, "fake onnx weights\n");
    assert!(cache.is_installed(&model(String::new(), ARCHIVE_SHA256)));
    let entries: Vec<_> = std::fs::read_dir(dir.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["tiny"], "temporary files left in cache");
}

#[test]
fn wrong_checksum_aborts_and_removes_partial_file() {
    let (base, _) = serve(ARCHIVE);
    let root = cache_dir("dl-bad-sum");
    let cache = ModelCache::new(&root);
    let wrong = "0".repeat(64);

    let err = cache
        .install(&model(format!("{base}/tiny.tar.bz2"), &wrong), |_, _| {})
        .unwrap_err();

    assert_eq!(
        err,
        Error::Checksum {
            model: ModelId::new("tiny").unwrap(),
            expected: wrong,
            actual: ARCHIVE_SHA256.into(),
        }
    );
    let leftovers: Vec<_> = std::fs::read_dir(&root).unwrap().collect();
    assert!(leftovers.is_empty(), "cache not clean: {leftovers:?}");
}

#[test]
fn installed_model_is_not_downloaded_again() {
    let (base, hits) = serve(ARCHIVE);
    let cache = ModelCache::new(cache_dir("dl-twice"));
    let info = model(format!("{base}/tiny.tar.bz2"), ARCHIVE_SHA256);

    let first = cache.install(&info, |_, _| {}).unwrap();
    let mut called = false;
    let second = cache.install(&info, |_, _| called = true).unwrap();

    assert_eq!(first, second);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(!called);
}

#[test]
fn plain_file_is_stored_under_its_url_name() {
    const ONNX: &[u8] = b"single onnx file";
    let (base, _) = serve(ONNX);
    let cache = ModelCache::new(cache_dir("dl-plain"));
    let sha: String = Sha256::digest(ONNX)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

    let dir = cache
        .install(&model(format!("{base}/m.onnx"), &sha), |_, _| {})
        .unwrap();

    assert_eq!(std::fs::read(dir.join("m.onnx")).unwrap(), ONNX);
}

#[test]
fn offline_mode_fails_for_missing_model() {
    let (base, hits) = serve(ARCHIVE);
    let cache = ModelCache::new(cache_dir("dl-offline")).offline();

    let err = cache
        .install(
            &model(format!("{base}/tiny.tar.bz2"), ARCHIVE_SHA256),
            |_, _| {},
        )
        .unwrap_err();

    assert_eq!(err, Error::Offline(ModelId::new("tiny").unwrap()));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn offline_policy_blocks_download_before_any_connection() {
    let (base, hits) = serve(ARCHIVE);
    let cache = ModelCache::new(cache_dir("dl-policy-offline"))
        .with_policy(&NetworkPolicy::from_env_value(Some("1")));

    let err = cache
        .install(
            &model(format!("{base}/tiny.tar.bz2"), ARCHIVE_SHA256),
            |_, _| {},
        )
        .unwrap_err();

    assert_eq!(err, Error::Offline(ModelId::new("tiny").unwrap()));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn online_policy_keeps_explicit_download_working() {
    let (base, hits) = serve(ARCHIVE);
    let cache = ModelCache::new(cache_dir("dl-policy-online"))
        .with_policy(&NetworkPolicy::from_env_value(None));

    cache
        .install(
            &model(format!("{base}/tiny.tar.bz2"), ARCHIVE_SHA256),
            |_, _| {},
        )
        .unwrap();

    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[test]
fn plain_http_is_rejected_for_non_loopback_hosts() {
    let cache = ModelCache::new(cache_dir("dl-http"));

    let err = cache
        .install(
            &model("http://example.org/m.onnx".into(), ARCHIVE_SHA256),
            |_, _| {},
        )
        .unwrap_err();

    assert!(matches!(err, Error::Download { .. }), "{err:?}");
}

fn import_only(sha256: &str) -> ModelInfo {
    ModelInfo {
        url: None,
        ..model(String::new(), sha256)
    }
}

fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn model_without_url_cannot_be_downloaded() {
    let cache = ModelCache::new(cache_dir("dl-no-url"));

    let err = cache
        .install(&import_only(ARCHIVE_SHA256), |_, _| {})
        .unwrap_err();

    assert_eq!(err, Error::ImportRequired(ModelId::new("tiny").unwrap()));
}

#[test]
fn import_installs_a_local_file_with_matching_checksum_even_offline() {
    const ONNX: &[u8] = b"exported onnx";
    let root = cache_dir("import-ok");
    let source = root.with_extension("onnx");
    std::fs::write(&source, ONNX).unwrap();
    let cache = ModelCache::new(&root).offline();
    let info = import_only(&sha_hex(ONNX));

    let dir = cache.import(&info, &source).unwrap();

    assert_eq!(std::fs::read(dir.join("tiny.onnx")).unwrap(), ONNX);
    assert!(cache.is_installed(&info));
    assert!(source.exists(), "the source file is copied, not moved");
}

#[test]
fn import_unpacks_an_archive_model_like_a_download() {
    let root = cache_dir("import-archive");
    let source = root.with_extension("tar.bz2");
    std::fs::write(&source, ARCHIVE).unwrap();
    let cache = ModelCache::new(&root);
    let info = model("https://example.org/tiny.tar.bz2".into(), ARCHIVE_SHA256);

    let dir = cache.import(&info, &source).unwrap();

    assert!(dir.join("tiny-model/model.onnx").exists());
}

#[test]
fn import_with_wrong_checksum_installs_nothing() {
    let root = cache_dir("import-bad-sum");
    let source = root.with_extension("onnx");
    std::fs::write(&source, b"something else").unwrap();
    let cache = ModelCache::new(&root);
    let info = import_only(ARCHIVE_SHA256);

    let err = cache.import(&info, &source).unwrap_err();

    assert!(matches!(err, Error::Checksum { .. }), "{err:?}");
    assert!(!cache.is_installed(&info));
    let leftovers: Vec<_> = std::fs::read_dir(&root).unwrap().collect();
    assert!(leftovers.is_empty(), "cache not clean: {leftovers:?}");
}

#[test]
fn import_of_a_missing_file_fails_with_open_error() {
    let cache = ModelCache::new(cache_dir("import-missing"));

    let err = cache
        .import(&import_only(ARCHIVE_SHA256), "no/such/file.onnx".as_ref())
        .unwrap_err();

    assert!(matches!(err, Error::Open { .. }), "{err:?}");
}

/// Downloads the real default model (about 35 MB) and verifies the manifest checksum.
#[test]
#[ignore = "needs network"]
fn downloads_builtin_default_model() {
    let registry = Registry::builtin();
    let cache = ModelCache::new(cache_dir("dl-real"));

    let dir = cache.install(registry.default_model(), |_, _| {}).unwrap();

    assert!(dir.read_dir().unwrap().next().is_some());
}

#[test]
fn concurrent_installs_of_one_model_download_it_once() {
    let (base, hits) = serve(ARCHIVE);
    let cache = ModelCache::new(cache_dir("dl-concurrent"));
    let tiny = model(format!("{base}/tiny.tar.bz2"), ARCHIVE_SHA256);

    std::thread::scope(|s| {
        let installs: Vec<_> = (0..4)
            .map(|_| s.spawn(|| cache.install(&tiny, |_, _| {})))
            .collect();
        for install in installs {
            install.join().unwrap().unwrap();
        }
    });

    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
