//! Hardware that runs the inference: the CPU, or a GPU through an optional ONNX Runtime
//! execution provider (Cargo features `directml` and `cuda`).

use ort::ep::ExecutionProviderDispatch;
use ort::session::builder::SessionBuilder;
use serde::{Deserialize, Serialize};

/// Where a model runs. A GPU that is not compiled in or not usable falls back to the CPU.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    #[default]
    Cpu,
    /// Any DirectX 12 GPU on Windows; needs the `directml` feature.
    Directml,
    /// NVIDIA GPUs with CUDA and cuDNN installed; needs the `cuda` feature.
    Cuda,
}

impl Device {
    fn name(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Directml => "directml",
            Self::Cuda => "cuda",
        }
    }
}

/// How the note on a GPU that fell back to the CPU ends, so a UI can tell it apart.
pub const CPU_FALLBACK_NOTE: &str = "running on the CPU";

/// Registers `device` on `builder`. If that fails the builder stays on the CPU and the
/// second value says why.
pub(crate) fn register(
    builder: SessionBuilder,
    device: Device,
) -> (SessionBuilder, Option<String>) {
    let fallback = |reason: &dyn std::fmt::Display| {
        Some(format!(
            "{} unavailable ({reason}), {CPU_FALLBACK_NOTE}",
            device.name()
        ))
    };
    if device == Device::Cpu {
        return (builder, None);
    }
    let Some(provider) = provider(device) else {
        return (builder, fallback(&"not compiled in"));
    };
    match builder.with_execution_providers([provider.error_on_failure()]) {
        Ok(builder) => (builder, None),
        Err(e) => {
            let note = fallback(&e);
            (e.recover(), note)
        }
    }
}

/// The execution provider of `device`, if it is compiled in.
fn provider(device: Device) -> Option<ExecutionProviderDispatch> {
    match device {
        #[cfg(feature = "directml")]
        Device::Directml => Some(ort::ep::DirectML::default().build()),
        #[cfg(feature = "cuda")]
        Device::Cuda => Some(ort::ep::CUDA::default().build()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::separate::environment;

    fn builder() -> SessionBuilder {
        ort::session::Session::builder(environment().unwrap()).unwrap()
    }

    #[test]
    fn cpu_needs_no_fallback() {
        let (_, note) = register(builder(), Device::Cpu);

        assert_eq!(note, None);
    }

    #[cfg(not(feature = "cuda"))]
    #[test]
    fn a_device_that_is_not_compiled_in_falls_back_to_the_cpu() {
        let (_, note) = register(builder(), Device::Cuda);

        assert_eq!(
            note.as_deref(),
            Some("cuda unavailable (not compiled in), running on the CPU")
        );
    }
}
