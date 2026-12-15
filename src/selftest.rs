//! `SEEKR_SELFTEST=<report file>`: verify that an installed copy has everything it needs.

use crate::db::Store;
use std::path::Path;

pub fn run(report: &Path) -> bool {
    let mut lines = Vec::new();
    let mut ok = true;
    let mut step = |name: &str, r: Result<String, String>| match r {
        Ok(m) => lines.push(format!("ok   {name}: {m}")),
        Err(e) => {
            ok = false;
            lines.push(format!("FAIL {name}: {e}"));
        }
    };
    step("sqlite+fts5", (|| {
        let mut s = Store::memory().map_err(|e| e.to_string())?;
        s.add_file("a.txt", 1.0, 1, "txt", &[(String::new(), "Çalışma raporu".into())], None).map_err(|e| e.to_string())?;
        let hits = s.keyword("CALISMA", 5).map_err(|e| e.to_string())?;
        if hits.len() == 1 { Ok("turkish folding search works".to_string()) } else { Err("search returned nothing".into()) }
    })());
    step("onnxruntime", crate::embed::check_runtime().map(|v| format!("loaded ({v})")).map_err(|e| e.to_string()));
    step("ocr", Ok(if crate::extract::ocr::available() { "Windows OCR available" } else { "no OCR language installed (images are skipped)" }.to_string()));
    step("language", Ok(crate::i18n::lang().to_string()));
    let _ = std::fs::write(report, lines.join("\n") + "\n");
    ok
}
