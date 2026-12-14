use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use directories::ProjectDirs;
use serde::Serialize;
use sha2::{Digest, Sha256};
use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::domain::ModelId;
use crate::error::{Error, Result};
use crate::network::NetworkPolicy;
use crate::registry::ModelInfo;

/// Environment variable that overrides the model cache directory.
pub const CACHE_DIR_ENV: &str = "VSPLIT_CACHE_DIR";

/// Installs in one process run one at a time, so two callers never write the same files.
static INSTALL: Mutex<()> = Mutex::new(());

/// File inside an installed model directory holding the verified SHA-256.
const MARKER: &str = ".sha256";

/// Install state of a model in the [`ModelCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelState {
    Installed,
    Missing,
    /// Installed for another manifest checksum, e.g. an older model version.
    ChecksumMismatch,
}

/// Local model store: downloads models once, verifies them and serves them offline afterwards.
#[derive(Debug, Clone)]
pub struct ModelCache {
    root: PathBuf,
    offline: bool,
}

impl ModelCache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            offline: false,
        }
    }

    /// [`CACHE_DIR_ENV`] if set, else the per-user cache directory,
    /// e.g. `%LOCALAPPDATA%\vsplit\cache\models` on Windows.
    pub fn default_root() -> Option<PathBuf> {
        std::env::var_os(CACHE_DIR_ENV)
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| ProjectDirs::from("", "", "vsplit").map(|d| d.cache_dir().join("models")))
    }

    /// Never use the network; only already installed models can be used.
    pub fn offline(mut self) -> Self {
        self.offline = true;
        self
    }

    /// Applies `policy`; an offline policy blocks every download.
    pub fn with_policy(self, policy: &NetworkPolicy) -> Self {
        if policy.offline { self.offline() } else { self }
    }

    /// True if downloads are blocked, e.g. by [`NetworkPolicy`].
    pub fn is_offline(&self) -> bool {
        self.offline
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn model_dir(&self, id: &ModelId) -> PathBuf {
        self.root.join(id.as_str())
    }

    /// True if the model is installed with exactly the checksum of `model`.
    pub fn is_installed(&self, model: &ModelInfo) -> bool {
        self.state(model) == ModelState::Installed
    }

    /// Compares the checksum recorded at install time with the one of `model`.
    pub fn state(&self, model: &ModelInfo) -> ModelState {
        match fs::read_to_string(self.model_dir(&model.id).join(MARKER)) {
            Err(_) => ModelState::Missing,
            Ok(sha) if sha == model.sha256 => ModelState::Installed,
            Ok(_) => ModelState::ChecksumMismatch,
        }
    }

    /// Downloads, verifies and unpacks `model` unless it is already installed.
    /// `progress` receives downloaded bytes and the total size if the server sent it.
    /// Returns the model directory.
    // shortcut: no lock against two processes installing the same model at once; installs in one process wait for each other; add a file lock if needed.
    pub fn install(
        &self,
        model: &ModelInfo,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> Result<PathBuf> {
        let _guard = INSTALL.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_installed(model) {
            return Ok(self.model_dir(&model.id));
        }
        let url = model
            .url
            .as_deref()
            .ok_or_else(|| Error::ImportRequired(model.id.clone()))?;
        if self.offline {
            return Err(Error::Offline(model.id.clone()));
        }
        let file_name = checked_file_name(url)?;
        self.store(model, &file_name, |part| download(url, part, &mut progress))
    }

    /// Installs `model` from a local `file`, e.g. one exported with tools/export, after
    /// checking it against the manifest SHA-256; works offline. Archives are unpacked as
    /// after a download, a model without URL is stored as `<id>.onnx`. Returns the model directory.
    pub fn import(&self, model: &ModelInfo, file: &Path) -> Result<PathBuf> {
        let _guard = INSTALL.lock().unwrap_or_else(PoisonError::into_inner);
        let file_name = match &model.url {
            Some(url) => checked_file_name(url)?,
            None => format!("{}.onnx", model.id),
        };
        self.store(model, &file_name, |part| {
            let read_error = |e: std::io::Error| Error::Open {
                path: file.to_owned(),
                reason: e.to_string(),
            };
            let mut source = File::open(file).map_err(read_error)?;
            copy_hashed(&mut source, part, read_error, &mut |_| {})
        })
    }

    /// Lets `fill` write the model file and return its SHA-256, verifies it and moves the
    /// unpacked result into the model directory; leaves no temporary files behind.
    fn store(
        &self,
        model: &ModelInfo,
        file_name: &str,
        fill: impl FnOnce(&Path) -> Result<String>,
    ) -> Result<PathBuf> {
        let dir = self.model_dir(&model.id);
        fs::create_dir_all(&self.root).map_err(|e| write_error(&self.root, e))?;

        let part = self.root.join(format!("{}.part", model.id));
        let staging = self.root.join(format!("{}.staging", model.id));
        let result =
            fill(&part).and_then(|actual| unpack(model, &actual, file_name, &part, &staging));
        let _ = fs::remove_file(&part);
        if let Err(e) = result {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }

        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| write_error(&dir, e))?;
        }
        fs::rename(&staging, &dir).map_err(|e| write_error(&dir, e))?;
        Ok(dir)
    }
}

fn unpack(
    model: &ModelInfo,
    actual: &str,
    file_name: &str,
    part: &Path,
    staging: &Path,
) -> Result<()> {
    if actual != model.sha256 {
        return Err(Error::Checksum {
            model: model.id.clone(),
            expected: model.sha256.clone(),
            actual: actual.to_owned(),
        });
    }

    if staging.exists() {
        fs::remove_dir_all(staging).map_err(|e| write_error(staging, e))?;
    }
    fs::create_dir_all(staging).map_err(|e| write_error(staging, e))?;
    if file_name.ends_with(".tar.bz2") {
        let archive = File::open(part).map_err(|e| write_error(part, e))?;
        // tar's unpack rejects absolute paths and `..` entries.
        tar::Archive::new(bzip2_rs::DecoderReader::new(archive))
            .unpack(staging)
            .map_err(|e| write_error(staging, e))?;
    } else {
        fs::rename(part, staging.join(file_name)).map_err(|e| write_error(staging, e))?;
    }
    let marker = staging.join(MARKER);
    fs::write(&marker, &model.sha256).map_err(|e| write_error(&marker, e))
}

/// Streams `url` into `dest` and returns the lowercase hex SHA-256 of the received bytes.
fn download(url: &str, dest: &Path, progress: &mut impl FnMut(u64, Option<u64>)) -> Result<String> {
    let failed = |reason: String| Error::Download {
        url: url.to_owned(),
        reason,
    };
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(url.starts_with("https://"))
        .build()
        .into();
    let response = agent.get(url).call().map_err(|e| failed(e.to_string()))?;
    let total = response.body().content_length();
    let mut body = response.into_body().into_reader();
    copy_hashed(&mut body, dest, |e| failed(e.to_string()), &mut |done| {
        progress(done, total)
    })
}

/// Copies `source` into `dest` and returns the lowercase hex SHA-256 of the bytes;
/// `progress` receives the bytes copied so far.
fn copy_hashed(
    source: &mut impl Read,
    dest: &Path,
    read_error: impl Fn(std::io::Error) -> Error,
    progress: &mut dyn FnMut(u64),
) -> Result<String> {
    let mut out = BufWriter::new(File::create(dest).map_err(|e| write_error(dest, e))?);
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    let mut done = 0;
    loop {
        let n = source.read(&mut buf).map_err(&read_error)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| write_error(dest, e))?;
        done += n as u64;
        progress(done);
    }
    out.flush().map_err(|e| write_error(dest, e))?;
    Ok(hex(&hasher.finalize()))
}

/// Lowercase hex, the form of SHA-256 sums in the manifest.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Allows HTTPS, plus plain HTTP to loopback for tests, and returns a safe file name from the URL path.
fn checked_file_name(url: &str) -> Result<String> {
    let invalid = |reason: &str| Error::Download {
        url: url.to_owned(),
        reason: reason.to_owned(),
    };
    let uri: Uri = url.parse().map_err(|_| invalid("not a valid URL"))?;
    match (uri.scheme_str(), uri.host()) {
        (Some("https"), Some(_)) | (Some("http"), Some("127.0.0.1")) => {}
        _ => return Err(invalid("only https URLs are allowed")),
    }
    let name = uri.path().rsplit('/').next().unwrap_or_default();
    let safe = !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    if !safe {
        return Err(invalid("URL must end in a plain file name"));
    }
    Ok(name.to_owned())
}

fn write_error(path: &Path, e: std::io::Error) -> Error {
    Error::Write {
        path: path.to_owned(),
        reason: e.to_string(),
    }
}
