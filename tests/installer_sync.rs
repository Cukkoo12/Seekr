//! The installer script downloads the same model files as the app: keep URLs and hashes in sync.

use seekr::embed::{FILES, MIRRORS};

fn iss() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/packaging/installer.iss")).unwrap()
}

#[test]
fn installer_model_urls_and_hashes_match_the_app() {
    let iss = iss();
    for mirror in MIRRORS {
        assert!(iss.contains(mirror), "installer is missing {mirror}");
    }
    for (_, sha) in FILES {
        assert!(iss.contains(sha), "installer is missing {sha}");
    }
}

#[test]
fn installer_ships_the_right_files() {
    let iss = iss();
    for needle in [
        "SetupIconFile=..\\assets\\seekr.ico",
        "target\\release\\Seekr.exe",
        "target\\release\\onnxruntime.dll",
        "Name: \"downloadmodel\"",
    ] {
        assert!(iss.contains(needle), "installer script lacks {needle}");
    }
    assert!(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/seekr.ico")).exists());
}
