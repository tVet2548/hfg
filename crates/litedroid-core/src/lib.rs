pub mod adb;
pub mod config;
pub mod emulator_engine;
pub mod hardware_probe;
pub mod instance;
pub mod package_registry;
pub mod paths;
pub mod rom_patcher;
pub mod sdk_manager;

pub use config::{AppSettings, GpuBackend, HardwareProfile, HypervisorType};
pub use hardware_probe::{HardwareReport, probe_hardware};
pub use instance::{AndroidVersion, InstanceInfo, InstanceManager, InstanceStatus};
pub use package_registry::{PackageDefinition, PackageRegistry, ResolvedAsset};
pub use paths::{AppPaths, RunMode};
