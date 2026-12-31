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
