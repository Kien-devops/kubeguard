use std::{fs, path::PathBuf};

use kube::CustomResourceExt;
use kubeguard::crd::{SystemError, SystemMonitor};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from("deploy/crds");
    fs::create_dir_all(&out_dir)?;

    let monitor_crd = serde_yaml::to_string(&SystemMonitor::crd())?;
    let error_crd = serde_yaml::to_string(&SystemError::crd())?;

    fs::write(out_dir.join("systemmonitors.kubeguard.io.yaml"), monitor_crd)?;
    fs::write(out_dir.join("systemerrors.kubeguard.io.yaml"), error_crd)?;

    println!("Generated CRD manifests in {}", out_dir.display());
    Ok(())
}
