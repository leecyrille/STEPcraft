// Release builds on Windows are GUI programs: no console window when
// started from a shortcut or a front end (see `console`).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! StepStream game binary. See docs/SPEC.md and the crate docs in `lib.rs`.
fn main() -> anyhow::Result<()> {
    stepcraft::run()
}
