pub mod ai;
pub mod camera;
pub mod commands;
pub mod components;
pub mod driver;
pub mod hardware;
pub mod inspector;
pub mod parser;
pub mod protocols;
pub mod recorder;
pub mod report;
pub mod requirements;
pub mod runner;
pub mod updater;
pub mod utils;

// Re-export common items
pub use driver::list_devices;
pub use report::generate_report;
pub use runner::run_tests;
