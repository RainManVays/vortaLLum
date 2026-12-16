//! Optional diagnostics for a trusted executable. No weights or scan roots.
use std::path::PathBuf;
use vortallum_engine::{devices, probe_server};

#[test]
#[ignore = "provide VORTALLUM_PROBE_SERVER and VORTALLUM_PROBE_ENGINE"]
fn server_capabilities_without_weights() {
    let path = PathBuf::from(std::env::var("VORTALLUM_PROBE_SERVER").unwrap());
    let engine = std::env::var("VORTALLUM_PROBE_ENGINE").unwrap();
    let devices = devices::cuda_devices().unwrap_or_default();
    let p = probe_server(&engine, &path, &devices).unwrap();
    eprintln!("{p}");
    assert!(p["version"].is_string());
    assert_eq!(p["cpu"], true);
}
