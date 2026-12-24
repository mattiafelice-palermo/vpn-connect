//! Adds icon, manifest and version details with the Windows SDK's own resource compiler.
use std::{env, fs, path::PathBuf, process::Command};

fn rc() -> PathBuf {
    let base = PathBuf::from(env::var("ProgramFiles(x86)").unwrap_or(r"C:\Program Files (x86)".into())).join(r"Windows Kits\10\bin");
    let mut v: Vec<_> = fs::read_dir(&base).into_iter().flatten().flatten().map(|d| d.path().join(r"x64\rc.exe")).filter(|p| p.exists()).collect();
    v.sort();
    v.pop().expect("rc.exe not found: install the Windows SDK with the Visual Studio Build Tools")
}

fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=build.rs");
    // setup.exe carries every file of the staged install folder
    let mut list = String::from("static FILES: &[(&str, &[u8])] = &[");
    if env::var_os("CARGO_FEATURE_BUNDLE").is_some() {
        println!("cargo:rerun-if-env-changed=VPN_CONNECT_STAGE");
        let stage = PathBuf::from(env::var("VPN_CONNECT_STAGE").expect("set VPN_CONNECT_STAGE, or use build.ps1"));
        println!("cargo:rerun-if-changed={}", stage.display());
        let mut dirs = vec![stage.clone()];
        while let Some(d) = dirs.pop() {
            for f in fs::read_dir(d).unwrap().flatten().map(|f| f.path()) {
                if f.is_dir() { dirs.push(f); continue; }
                list += &format!("({:?}, include_bytes!({:?})),", f.strip_prefix(&stage).unwrap().display().to_string(), f.display().to_string());
            }
        }
    }
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("files.rs"), list + "];").unwrap();
    let root = env::var("CARGO_MANIFEST_DIR").unwrap().replace('\\', "/");
    let ver = env::var("CARGO_PKG_VERSION").unwrap();
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc = rc();
    for (bin, manifest, desc) in [("vpn-connect", "app", "VPN Connect"), ("vpn-connect-service", "app", "VPN Connect background service"), ("setup", "setup", "VPN Connect setup")] {
        let v = ver.replace('.', ",");
        let src = format!("1 ICON \"{root}/assets/app.ico\"\n2 ICON \"{root}/assets/connected.ico\"\n3 ICON \"{root}/assets/problem.ico\"\n4 ICON \"{root}/assets/off.ico\"\n5 ICON \"{root}/assets/busy.ico\"\n1 24 \"{root}/assets/{manifest}.manifest\"\n1 VERSIONINFO\nFILEVERSION {v},0\nPRODUCTVERSION {v},0\nBEGIN\nBLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904b0\"\nBEGIN\nVALUE \"FileDescription\", \"{desc}\"\nVALUE \"ProductName\", \"VPN Connect\"\nVALUE \"FileVersion\", \"{ver}\"\nVALUE \"ProductVersion\", \"{ver}\"\nVALUE \"LegalCopyright\", \"GPL-3.0-or-later\"\nEND\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n");
        let (f, res) = (out.join(format!("{bin}.rc")), out.join(format!("{bin}.res")));
        fs::write(&f, src).unwrap();
        assert!(Command::new(&rc).args(["/nologo", "/fo"]).arg(&res).arg(&f).status().unwrap().success());
        println!("cargo:rustc-link-arg-bin={bin}={}", res.display());
    }
}
