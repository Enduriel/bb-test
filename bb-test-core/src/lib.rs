//! Battle Brothers mod tests (docs/format.md): test files, the harness mod a run mounts,
//! reading a run's output from the game's log and comparing it, and what the runners
//! share with the modern engine: finding the game ([`install`]), taking turns with the
//! game ([`game_queue`]) and the installed mods a run on the original sets aside
//! ([`mods_aside`]).

pub mod compare;
pub mod game_queue;
pub mod group;
pub mod harness;
pub mod install;
pub mod json;
pub mod log_html;
pub mod mods_aside;
pub mod output;
pub mod sha256;
pub mod test_file;
pub mod zip;
