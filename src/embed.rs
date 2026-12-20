//! Embedding: multilingual-e5-small (vocabulary pruned for Turkish/English) on ONNX Runtime,
//! plus the checksum-verified model download. Model files are shared with the Python version.

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tokenizers::{PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub const MODEL_ID: &str = "e5-small-lite-1";
/// Where the model files are downloaded from, in order (Hugging Face is much faster for most
/// connections; the GitHub release is the backup).
pub const MIRRORS: [&str; 2] = [
    "https://huggingface.co/Cukkoo12/seekr-e5-small-lite/resolve/main",
    "https://github.com/Cukkoo12/seekr/releases/download/model-e5-small-lite-1",
];
/// (file name, SHA-256)
pub const FILES: [(&str, &str); 2] = [
    ("model.onnx", "b4250c8ef123a2ac0dd95c643eca5b98181ea2bf992d8c3e7bb7c787be4a67ab"),
    ("tokenizer.json", "d828d239de2365de03a558bef98a936d64b4d3bec85b7e11fb50a9b511256f16"),
];
const MAX_LEN: usize = 512;
pub const DIM: usize = 384;

pub trait Embedder {
    fn model_id(&self) -> &str;
    /// Verify the embedder can initialize before touching or resetting the index.
    fn ensure_ready(&mut self) -> Result<(), BoxError> {
        Ok(())
    }
    fn embed_passages(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, BoxError>;
    fn embed_query(&mut self, text: &str) -> Result<Vec<f32>, BoxError>;
}

pub fn model_ready(dir: &Path) -> bool {
    FILES.iter().all(|(name, _)| dir.join(name).metadata().is_ok_and(|m| m.is_file() && m.len() > 0))
}

fn file_sha256_matches(path: &Path, expected: &str) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    digest == expected
}

/// Download the model files into `dir` (verifying SHA-256). `progress(name, done, total)` in bytes.
pub fn download_model(dir: &Path, progress: &mut dyn FnMut(&str, u64, u64)) -> Result<(), BoxError> {
    std::fs::create_dir_all(dir)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build())
        .timeout_global(Some(std::time::Duration::from_secs(900)))
        .build()
        .into();
    for (name, sha256) in FILES {
        let dest = dir.join(name);
        if dest.exists() {
            if file_sha256_matches(&dest, sha256) {
                continue;
            }
            let _ = std::fs::remove_file(&dest); // corrupt or truncated file: re-download
        }
        let tmp = dir.join(format!("{name}.part"));
        let mut last_err: BoxError = "no download source".into();
        let mut ok = false;
        for base in MIRRORS {
            match fetch(&agent, &format!("{base}/{name}"), &tmp, name, sha256, progress) {
                Ok(()) => {
                    ok = true;
                    break;
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    last_err = e; // try the next source
                }
            }
        }
        if !ok {
            return Err(last_err);
        }
        std::fs::rename(&tmp, &dest)?;
    }
    Ok(())
}

/// Download one file to `tmp` and verify its SHA-256.
fn fetch(
    agent: &ureq::Agent,
    url: &str,
    tmp: &Path,
    name: &str,
    sha256: &str,
    progress: &mut dyn FnMut(&str, u64, u64),
) -> Result<(), BoxError> {
    let resp = agent.get(url).call()?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let mut reader = resp.into_body().into_reader();
    let mut file = std::fs::File::create(tmp)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(name, done, total);
    }
    drop(file);
    let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if digest != sha256 {
        return Err(format!("Checksum mismatch for {name}; the download was discarded.").into());
    }
    Ok(())
}

fn ort_dll_path() -> PathBuf {
    if let Some(p) = std::env::var_os("ORT_DYLIB_PATH") {
        return PathBuf::from(p);
    }
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    exe_dir.join(if cfg!(windows) { "onnxruntime.dll" } else { "libonnxruntime.so" })
}

fn ort_err<E: std::fmt::Display>(e: E) -> BoxError {
    e.to_string().into()
}

/// The process-wide ONNX Runtime environment, loaded from onnxruntime.dll next to the executable.
fn ort_env() -> Result<&'static ort::environment::Environment, BoxError> {
    static ENV: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| {
        ort::init_from(ort_dll_path()).map_err(|e| e.to_string())?.build().map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|e| e.clone().into())
}

/// Load onnxruntime.dll and return its version string (used by the installer self-test).
pub fn check_runtime() -> Result<String, BoxError> {
    ort_env()?;
    Ok(ort::info().to_string())
}

pub struct E5Embedder {
    session: ort::session::Session,
    tok: Tokenizer,
    wants_type_ids: bool,
}

impl E5Embedder {
    pub fn new(dir: &Path, threads: Option<usize>) -> Result<E5Embedder, BoxError> {
        if !model_ready(dir) {
            return Err(format!("Model not found in {}. Download it with `seekr model`.", dir.display()).into());
        }
        let env = ort_env()?;
        let n = threads
            .or_else(|| std::env::var("SEEKR_THREADS").ok().and_then(|v| v.parse().ok()))
            .unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).min(8));
        // Spinning threads keep burning CPU and collapse when other programs compete for the cores.
        let spin = false;
        let session = ort::session::Session::builder(env)
            .map_err(ort_err)?
            .with_intra_threads(n)
            .map_err(ort_err)?
            .with_intra_op_spinning(spin)
            .map_err(ort_err)?
            .with_inter_op_spinning(spin)
            .map_err(ort_err)?
            .commit_from_file(dir.join("model.onnx"))
            .map_err(ort_err)?;
        let wants_type_ids = session.inputs().iter().any(|i| i.name() == "token_type_ids");
        let mut tok = Tokenizer::from_file(dir.join("tokenizer.json"))?;
        tok.with_truncation(Some(TruncationParams { max_length: MAX_LEN, ..Default::default() }))?;
        tok.with_padding(Some(PaddingParams {
            strategy: PaddingStrategy::BatchLongest,
            pad_id: 1,
            pad_token: "<pad>".into(),
            ..Default::default()
        }));
        Ok(E5Embedder { session, tok, wants_type_ids })
    }

    /// Encode a single already-prefixed batch (expected length <= BATCH for best CPU efficiency).
    fn embed_batch(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, BoxError> {
        if texts.is_empty() {
            return Ok(vec![]);
        }
        let enc = self.tok.encode_batch(texts.iter().map(|s| s.as_str()).collect::<Vec<_>>(), true)?;
        let t = enc[0].get_ids().len();
        let b = enc.len();
        let mut ids = Vec::with_capacity(b * t);
        let mut mask = Vec::with_capacity(b * t);
        for e in &enc {
            ids.extend(e.get_ids().iter().map(|&x| x as i64));
            mask.extend(e.get_attention_mask().iter().map(|&x| x as i64));
        }
        let mut inputs = ort::inputs![
            "input_ids" => ort::value::Tensor::from_array(([b, t], ids)).map_err(ort_err)?,
            "attention_mask" => ort::value::Tensor::from_array(([b, t], mask.clone())).map_err(ort_err)?,
        ];
        if self.wants_type_ids {
            inputs.push((
                "token_type_ids".into(),
                ort::value::Tensor::from_array(([b, t], vec![0i64; b * t])).map_err(ort_err)?.into(),
            ));
        }
        let outputs = self.session.run(inputs).map_err(ort_err)?;
        let (shape, hidden) = outputs[0].try_extract_tensor::<f32>().map_err(ort_err)?; // (b, t, DIM)
        let dims: &[i64] = shape;
        if dims.len() != 3 || dims[0] as usize != b || dims[1] as usize != t || dims[2] as usize != DIM || hidden.len() < b * t * DIM {
            return Err(format!("Unexpected model output shape: {dims:?} (expected [{b}, {t}, {DIM}])").into());
        }
        let mut out = Vec::with_capacity(b);
        for row in 0..b {
            let mut pooled = vec![0f32; DIM];
            let mut count = 0f32;
            for pos in 0..t {
                if mask[row * t + pos] == 0 {
                    continue;
                }
                count += 1.0;
                let base = (row * t + pos) * DIM;
                for (k, p) in pooled.iter_mut().enumerate() {
                    *p += hidden[base + k];
                }
            }
            let denom = count.max(1e-9);
            pooled.iter_mut().for_each(|p| *p /= denom);
            let norm = pooled.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
            pooled.iter_mut().for_each(|p| *p /= norm);
            out.push(pooled);
        }
        Ok(out)
    }

    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, BoxError> {
        let mut order: Vec<usize> = (0..texts.len()).collect();
        order.sort_by_key(|&i| texts[i].len()); // similar lengths together
        let mut out: Vec<Vec<f32>> = vec![vec![]; texts.len()];
        for group in order.chunks(EMBED_BATCH) {
            let batch_texts: Vec<String> = group.iter().map(|&i| texts[i].clone()).collect();
            for (v, &orig) in self.embed_batch(&batch_texts)?.into_iter().zip(group) {
                out[orig] = v;
            }
        }
        Ok(out)
    }
}

const EMBED_BATCH: usize = 8; // small batches beat big ones on CPU (less padding)

impl Embedder for E5Embedder {
    fn model_id(&self) -> &str {
        MODEL_ID
    }
    fn embed_passages(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, BoxError> {
        let prefixed: Vec<String> = texts.iter().map(|t| format!("passage: {t}")).collect();
        self.embed(&prefixed)
    }
    fn embed_query(&mut self, text: &str) -> Result<Vec<f32>, BoxError> {
        Ok(self.embed(&[format!("query: {text}")])?.remove(0))
    }
}

/// A value that is created on first use and dropped again after it has been idle for a while.
/// Used for the model: ~140 MB of RAM that is only needed while searching or indexing.
pub struct IdleCache<T> {
    slot: Mutex<Option<T>>,
    last_used: Mutex<std::time::Instant>,
    idle: std::time::Duration,
}

impl<T: Send + 'static> IdleCache<T> {
    pub fn new(idle: std::time::Duration) -> Arc<IdleCache<T>> {
        let cache = Arc::new(IdleCache { slot: Mutex::new(None), last_used: Mutex::new(std::time::Instant::now()), idle });
        // a small background thread that lets go of the value once nobody has used it for `idle`
        let weak = Arc::downgrade(&cache);
        let period = (idle / 4).clamp(std::time::Duration::from_millis(20), std::time::Duration::from_secs(10));
        std::thread::Builder::new()
            .name("seekr-idle".into())
            .spawn(move || {
                while let Some(c) = weak.upgrade() {
                    c.unload_if_idle();
                    drop(c);
                    std::thread::sleep(period);
                }
            })
            .ok();
        cache
    }

    pub fn is_loaded(&self) -> bool {
        self.slot.lock().map(|s| s.is_some()).unwrap_or(false)
    }

    /// Drop the value if it has been idle long enough (and is not in use right now).
    pub fn unload_if_idle(&self) -> bool {
        let idle_long_enough = self.last_used.lock().map(|t| t.elapsed() >= self.idle).unwrap_or(false);
        if !idle_long_enough {
            return false;
        }
        match self.slot.try_lock() {
            Ok(mut slot) => slot.take().is_some(),
            Err(_) => false, // in use
        }
    }

    pub fn with<R>(
        &self,
        load: impl FnOnce() -> Result<T, BoxError>,
        f: impl FnOnce(&mut T) -> Result<R, BoxError>,
    ) -> Result<R, BoxError> {
        let mut guard = self.slot.lock().map_err(|_| BoxError::from("the model lock is poisoned"))?;
        if guard.is_none() {
            *guard = Some(load()?);
            if let Ok(mut t) = self.last_used.lock() {
                *t = std::time::Instant::now();
            }
        }
        let result = f(guard.as_mut().unwrap());
        if let Ok(mut t) = self.last_used.lock() {
            *t = std::time::Instant::now();
        }
        result
    }

    /// Run `f` immediately if the value is currently loaded and not locked; never loads or blocks.
    pub fn try_with_loaded<R>(&self, f: impl FnOnce(&mut T) -> Result<R, BoxError>) -> Option<Result<R, BoxError>> {
        let mut guard = self.slot.try_lock().ok()?;
        let val = guard.as_mut()?;
        let result = f(val);
        if let Ok(mut t) = self.last_used.lock() {
            *t = std::time::Instant::now();
        }
        Some(result)
    }
}

/// One model session for the whole process (window, background jobs, folder watcher): loaded on
/// first use, unloaded after a couple of idle minutes, shared through cheap clones. Saves ~100 MB
/// and a second model load compared with one session per component, and ~140 MB while idle. The
/// lock is held per call, so a long indexing job never blocks a search for more than one batch.
#[derive(Clone)]
pub struct SharedEmbedder {
    dir: PathBuf,
    cache: Arc<IdleCache<E5Embedder>>,
}

impl SharedEmbedder {
    /// The process-wide instance (uses the configured model folder).
    pub fn global() -> SharedEmbedder {
        static G: OnceLock<SharedEmbedder> = OnceLock::new();
        G.get_or_init(|| {
            let secs = std::env::var("SEEKR_IDLE_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
            SharedEmbedder { dir: crate::config::model_dir(), cache: IdleCache::new(std::time::Duration::from_secs(secs)) }
        })
        .clone()
    }

    pub fn model_files_present(&self) -> bool {
        model_ready(&self.dir)
    }

    pub fn is_loaded(&self) -> bool {
        self.cache.is_loaded()
    }

    /// Load the model now (instead of at the first embedding). Returns false if it cannot be loaded.
    pub fn ensure_loaded(&self) -> bool {
        self.with(|_| Ok(())).is_ok()
    }

    /// Embed a query immediately if the model is already loaded and uncontended. Never loads or blocks.
    pub fn try_embed_query_if_loaded(&self, text: &str) -> Option<Result<Vec<f32>, BoxError>> {
        self.cache.try_with_loaded(|m| m.embed_query(text))
    }

    fn with<R>(&self, f: impl FnOnce(&mut E5Embedder) -> Result<R, BoxError>) -> Result<R, BoxError> {
        let dir = self.dir.clone();
        self.cache.with(move || E5Embedder::new(&dir, None), f)
    }
}

impl Embedder for SharedEmbedder {
    fn model_id(&self) -> &str {
        MODEL_ID
    }
    fn ensure_ready(&mut self) -> Result<(), BoxError> {
        self.with(|_| Ok(()))
    }
    fn embed_passages(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, BoxError> {
        // Lock per small batch so a background indexing job never stalls a UI search for long.
        let mut order: Vec<usize> = (0..texts.len()).collect();
        order.sort_by_key(|&i| texts[i].len());
        let mut out: Vec<Vec<f32>> = vec![vec![]; texts.len()];
        for group in order.chunks(EMBED_BATCH) {
            let batch: Vec<String> = group.iter().map(|&i| format!("passage: {}", texts[i])).collect();
            let vecs = self.with(|m| m.embed_batch(&batch))?;
            for (v, &orig) in vecs.into_iter().zip(group) {
                out[orig] = v;
            }
        }
        Ok(out)
    }
    fn embed_query(&mut self, text: &str) -> Result<Vec<f32>, BoxError> {
        self.with(|m| m.embed_query(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn idle_cache_loads_lazily_and_lets_go_when_idle() {
        let loads = Arc::new(AtomicUsize::new(0));
        let cache: Arc<IdleCache<u32>> = IdleCache::new(Duration::from_millis(80));
        assert!(!cache.is_loaded());
        let l = loads.clone();
        let v = cache.with(move || { l.fetch_add(1, Ordering::SeqCst); Ok(7) }, |x| Ok(*x + 1)).unwrap();
        assert_eq!(v, 8);
        assert!(cache.is_loaded());
        // used again right away: still loaded, not loaded a second time
        let l = loads.clone();
        cache.with(move || { l.fetch_add(1, Ordering::SeqCst); Ok(7) }, |x| Ok(*x)).unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert!(!cache.unload_if_idle(), "just used");
        std::thread::sleep(Duration::from_millis(400)); // the idle thread unloads it
        assert!(!cache.is_loaded());
        let l = loads.clone();
        cache.with(move || { l.fetch_add(1, Ordering::SeqCst); Ok(7) }, |x| Ok(*x)).unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 2, "loaded again after being unloaded");
    }

    #[test]
    fn idle_cache_try_with_loaded_never_loads() {
        let cache: Arc<IdleCache<u32>> = IdleCache::new(Duration::from_secs(60));
        assert!(cache.try_with_loaded(|x| Ok(*x)).is_none());
        cache.with(|| Ok(42), |x| Ok(*x)).unwrap();
        assert_eq!(cache.try_with_loaded(|x| Ok(*x + 1)).unwrap().unwrap(), 43);
    }

    #[test]
    fn model_ready_rejects_empty_files() {
        let dir = std::env::temp_dir().join(format!("seekr-mready-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, _) in FILES {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        assert!(!model_ready(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Deterministic, model-free embedder (hashed bag of words) for tests.
pub struct HashEmbedder {
    pub dim: usize,
}

impl HashEmbedder {
    fn vec(&self, text: &str) -> Vec<f32> {
        let mut v = vec![0f32; self.dim];
        for t in crate::textutil::tokens(text) {
            let h = Sha256::digest(t.as_bytes());
            let n = u64::from_le_bytes(h[..8].try_into().unwrap());
            v[(n % self.dim as u64) as usize] += if (n >> 63) & 1 == 1 { 1.0 } else { -1.0 };
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 {
            v.iter_mut().for_each(|x| *x /= norm);
        }
        v
    }
}

impl Embedder for HashEmbedder {
    fn model_id(&self) -> &str {
        "hash-test"
    }
    fn embed_passages(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, BoxError> {
        Ok(texts.iter().map(|t| self.vec(t)).collect())
    }
    fn embed_query(&mut self, text: &str) -> Result<Vec<f32>, BoxError> {
        Ok(self.vec(text))
    }
}
