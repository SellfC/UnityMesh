use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(status) = Command::new("rc.exe").arg("/?").output() {
        if !status.stdout.is_empty() || !status.stderr.is_empty() {
            return Some(PathBuf::from("rc.exe"));
        }
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = fs::read_dir(kits) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path().join("x64").join("rc.exe"))
            .filter(|p| p.is_file())
            .collect();
        versions.sort();
        if let Some(latest) = versions.pop() {
            return Some(latest);
        }
    }
    None
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let ico_path = manifest_dir
        .join("..")
        .join("..")
        .join("..")
        .join("payload")
        .join("app.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());

    let Some(rc_exe) = find_rc_exe() else {
        return;
    };
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
    let manifest_file = out_dir.join("UnityMeshSetup.manifest");
    let rc_file = out_dir.join("setup_res.rc");
    let res_file = out_dir.join("setup_res.res");

    let manifest_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <assemblyIdentity version="3.20.5.0" processorArchitecture="amd64" name="UnityMesh.Setup" type="win32"/>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <asmv3:application>
    <asmv3:windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </asmv3:windowsSettings>
  </asmv3:application>
</assembly>
"#;
    if fs::write(&manifest_file, manifest_xml).is_err() {
        return;
    }

    let mut rc_src = String::new();
    if ico_path.is_file() {
        let ico_esc = ico_path.display().to_string().replace('\\', "\\\\");
        rc_src.push_str(&format!("1 ICON \"{ico_esc}\"\r\n"));
    }
    let man_esc = manifest_file.display().to_string().replace('\\', "\\\\");
    rc_src.push_str(&format!("1 24 \"{man_esc}\"\r\n"));

    if fs::write(&rc_file, rc_src).is_err() {
        return;
    }
    if let Ok(out) = Command::new(rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_file)
        .arg(&rc_file)
        .output()
    {
        if out.status.success() && res_file.is_file() {
            println!(
                "cargo:rustc-link-arg-bin=UnityMeshSetup={}",
                res_file.display()
            );
        }
    }
}
