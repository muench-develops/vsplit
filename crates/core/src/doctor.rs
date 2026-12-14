//! Self-check of the machine and the installation: CPU, RAM, ONNX Runtime providers,
//! model cache and write access, each problem with advice.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

use ort::ep::ExecutionProvider;
use serde::Serialize;

use crate::VERSION;
use crate::domain::ModelId;
use crate::download::{ModelCache, ModelState};
use crate::preset::Hardware;
use crate::registry::Registry;

/// Everything `doctor` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoctorReport {
    pub vsplit_version: &'static str,
    pub cpu: Cpu,
    /// Total RAM.
    pub memory_mb: u64,
    pub providers: Vec<Provider>,
    pub models: Vec<ModelCheck>,
    /// The model cache first, then the other checked directories.
    pub dirs: Vec<DirCheck>,
    /// What to do about the problems found; empty if there are none.
    pub advice: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cpu {
    pub arch: &'static str,
    pub cores: usize,
    /// Detected SIMD extensions that speed up inference, e.g. `avx2`.
    pub features: Vec<&'static str>,
}

/// An ONNX Runtime execution provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Provider {
    pub name: &'static str,
    /// The bundled ONNX Runtime supports it.
    pub available: bool,
    /// vsplit is built with it, so a request with this `device` can run on it.
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelCheck {
    pub id: ModelId,
    pub state: ModelState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DirCheck {
    pub path: PathBuf,
    pub writable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// Checks the machine, the models of `registry` in `cache`, and write access to the
/// cache and to `dirs`. Missing directories count as writable if vsplit can create them.
pub fn doctor(registry: &Registry, cache: &ModelCache, dirs: &[PathBuf]) -> DoctorReport {
    let models: Vec<ModelCheck> = registry
        .models()
        .iter()
        .map(|model| ModelCheck {
            id: model.id.clone(),
            state: cache.state(model),
        })
        .collect();
    let dirs: Vec<DirCheck> = std::iter::once(cache.root())
        .chain(dirs.iter().map(PathBuf::as_path))
        .map(check_dir)
        .collect();
    let providers = providers();
    let advice = advice(&providers, &models, &dirs);
    DoctorReport {
        vsplit_version: VERSION,
        cpu: Cpu {
            arch: std::env::consts::ARCH,
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
            features: cpu_features(),
        },
        memory_mb: Hardware::detect().memory_mb,
        providers,
        models,
        dirs,
        advice,
    }
}

fn advice(providers: &[Provider], models: &[ModelCheck], dirs: &[DirCheck]) -> Vec<String> {
    let mut advice = Vec::new();
    if !providers.iter().any(|p| p.enabled && p.name != "cpu") {
        advice.push(
            "no GPU provider enabled; separation runs on the CPU (build with --features directml or cuda, see docs/gpu.md)"
                .to_owned(),
        );
    }
    if !models.iter().any(|m| m.state == ModelState::Installed) {
        advice.push(
            "no model installed: run vsplit models download <model> (MCP: download_model) while online"
                .to_owned(),
        );
    }
    for model in models
        .iter()
        .filter(|m| m.state == ModelState::ChecksumMismatch)
    {
        advice.push(format!(
            "model {} does not match its checksum: download it again",
            model.id
        ));
    }
    for dir in dirs.iter().filter(|d| !d.writable) {
        advice.push(format!(
            "cannot write to {}: choose another folder or fix its permissions",
            dir.path.display()
        ));
    }
    advice
}

fn check_dir(path: &Path) -> DirCheck {
    let problem = probe_write(path).err().map(|e| e.to_string());
    DirCheck {
        path: path.to_owned(),
        writable: problem.is_none(),
        problem,
    }
}

/// Creates and removes a file in `path`, or in its nearest existing parent if `path`
/// does not exist yet.
fn probe_write(path: &Path) -> std::io::Result<()> {
    let dir = path
        .ancestors()
        .find(|dir| dir.exists())
        .unwrap_or(Path::new("."));
    let probe = dir.join(format!(".vsplit-doctor-{}", std::process::id()));
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    fs::remove_file(probe)
}

/// Stands in for a provider to ask ONNX Runtime whether it was built with it; never
/// registered on a session.
macro_rules! probe {
    ($ty:ident, $name:literal) => {
        struct $ty;
        impl ExecutionProvider for $ty {
            const NAME: &'static str = $name;
            fn register(&self, _: &mut ort::session::builder::SessionBuilder) -> ort::Result<()> {
                Err(ort::Error::new("availability probe only"))
            }
        }
    };
}
probe!(DirectMl, "DmlExecutionProvider");
probe!(Cuda, "CUDAExecutionProvider");

fn providers() -> Vec<Provider> {
    [
        ("cpu", ort::ep::CPU::is_available(), true),
        (
            "directml",
            DirectMl::is_available(),
            cfg!(feature = "directml"),
        ),
        ("cuda", Cuda::is_available(), cfg!(feature = "cuda")),
    ]
    .into_iter()
    .map(|(name, available, enabled)| Provider {
        name,
        available: available.unwrap_or(false),
        enabled,
    })
    .collect()
}

#[cfg(target_arch = "x86_64")]
fn cpu_features() -> Vec<&'static str> {
    [
        ("sse4.1", std::arch::is_x86_feature_detected!("sse4.1")),
        ("avx", std::arch::is_x86_feature_detected!("avx")),
        ("avx2", std::arch::is_x86_feature_detected!("avx2")),
        ("fma", std::arch::is_x86_feature_detected!("fma")),
        ("avx512f", std::arch::is_x86_feature_detected!("avx512f")),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
    .collect()
}

#[cfg(target_arch = "aarch64")]
fn cpu_features() -> Vec<&'static str> {
    if std::arch::is_aarch64_feature_detected!("neon") {
        vec!["neon"]
    } else {
        Vec::new()
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn cpu_features() -> Vec<&'static str> {
    Vec::new()
}
