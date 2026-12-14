use serde::Serialize;

/// Environment variable that switches all network access off.
pub const OFFLINE_ENV: &str = "VSPLIT_OFFLINE";

/// What vsplit may do on the network. Telemetry, crash reports and uploads are never allowed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NetworkPolicy {
    pub offline: bool,
    pub telemetry: bool,
    pub crash_reports: bool,
    pub uploads: bool,
    pub network_use: &'static str,
}

impl NetworkPolicy {
    /// Policy from [`OFFLINE_ENV`] of the current process.
    pub fn from_env() -> Self {
        Self::from_env_value(std::env::var(OFFLINE_ENV).ok().as_deref())
    }

    /// Policy for a given value of [`OFFLINE_ENV`]; `1`, `true`, `yes` and `on` mean offline.
    pub fn from_env_value(value: Option<&str>) -> Self {
        let offline = value.is_some_and(|v| {
            ["1", "true", "yes", "on"]
                .iter()
                .any(|on| v.trim().eq_ignore_ascii_case(on))
        });
        Self {
            offline,
            telemetry: false,
            crash_reports: false,
            uploads: false,
            network_use: if offline {
                "none: only already installed models can be used"
            } else {
                "only explicitly requested model downloads over HTTPS with SHA-256 check"
            },
        }
    }
}
