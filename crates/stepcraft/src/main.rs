//! STEPcraft game binary. See docs/SPEC.md.
fn main() -> anyhow::Result<()> {
    env_logger::init();
    log::info!("STEPcraft {}", env!("CARGO_PKG_VERSION"));
    Ok(())
}
