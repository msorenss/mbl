//! OS abstractions: default directories, system memory, thermal monitoring and the platform profile.

pub mod dirs;
pub mod disk;
#[cfg(windows)]
pub mod limited;
pub mod netfs;
#[cfg(windows)]
pub mod private_data;
pub mod secret_file;
pub mod system;
pub mod thermal;

pub use dirs::TranscodeDirSelection;
pub use system::{PlatformDefaults, PlatformProfile};
pub use thermal::ThermalStatus;

/// This computer's name. Services on Linux have no `HOSTNAME` in their environment.
pub fn host_name() -> Option<String> {
    let name = std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}
