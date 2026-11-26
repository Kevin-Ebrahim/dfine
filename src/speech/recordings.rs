use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use dfine::Language;
use rodio::{Decoder, Source, buffer::SamplesBuffer};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use crate::wiktionary::{self, COMMONS, Recording, Recordings};

const MAX_BYTES: u64 = 12 * 1024 * 1024;
const NETWORK_WAIT: Duration = Duration::from_secs(5);

fn cache_file(key: &str, extension: &str) -> Option<PathBuf> {
    let root = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|p| p.join(".cache")))?;
    let digest = Sha256::digest(key.as_bytes());
    Some(
        root.join("dfine/audio")
            .join(format!("{digest:x}.{extension}")),
    )
}

fn read(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_BYTES).then_some(bytes)
}

fn store(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.persist(path)?;
    Ok(())
}

static CLIENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .user_agent(concat!(
            "dfine/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/Kevin-Ebrahim/dfine)"
        ))
        .max_redirects(0)
        .timeout_global(Some(NETWORK_WAIT))
        .build()
        .into()
});

pub fn discover(
    language: Language,
    word: &str,
    on_stale: impl FnOnce(Arc<Recordings>),
) -> Option<Arc<Recordings>> {
    let path = cache_file(&format!("{}/{}", language.code(), word), "json");
    let cached = path
        .as_deref()
        .and_then(read)
        .and_then(|bytes| serde_json::from_slice::<Recordings>(&bytes).ok())
        .map(Arc::new);
    if let (Some(path), Some(data)) = (&path, &cached) {
        let age = fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok());
        let days = if data.has_recordings() { 30 } else { 1 };
        if age.is_some_and(|age| age < Duration::from_secs(days * 86400)) {
            return Some(Arc::clone(data));
        }
        if data.has_recordings() {
            on_stale(Arc::clone(data));
        }
    }
    let url = format!(
        "https://en.wiktionary.org/w/rest.php/v1/page/{}/html",
        wiktionary::wiki_title(word)
    );
    let data = match CLIENT.get(&url).call() {
        Ok(mut r) if r.status().is_success() => r
            .body_mut()
            .with_config()
            .limit(MAX_BYTES)
            .read_to_string()
            .ok()
            .map(|html| wiktionary::parse(&html, language)),
        Err(ureq::Error::StatusCode(404)) => Some(Recordings::default()),
        _ => None,
    };
    let Some(data) = data else {
        return cached;
    };
    if let Some(path) = path
        && let Ok(bytes) = serde_json::to_vec(&data)
    {
        let _ = store(&path, &bytes);
    }
    Some(Arc::new(data))
}

fn decode(bytes: &[u8]) -> Option<SamplesBuffer> {
    let decoder = Decoder::try_from(Cursor::new(bytes.to_owned())).ok()?;
    let channels = decoder.channels();
    let rate = decoder.sample_rate();
    // Pronunciations are short. Bound decoded memory as well as download size.
    let limit = (u64::from(channels.get()) * u64::from(rate.get()) * 60).min(8_000_000) as usize;
    let samples: Vec<_> = decoder.take(limit + 1).collect();
    if samples.len() > limit || !samples.iter().any(|s| s.is_finite() && s.abs() > 0.0001) {
        return None;
    }
    Some(SamplesBuffer::new(channels, rate, samples))
}

pub fn audio(recordings: &[Recording]) -> Option<(usize, SamplesBuffer)> {
    if recordings.is_empty() {
        return None;
    }
    let deadline = Instant::now() + NETWORK_WAIT;
    for (index, clip) in recordings.iter().enumerate() {
        let path = cache_file(&clip.file, "audio");
        if let Some(audio) = path.as_deref().and_then(read).and_then(|b| decode(&b)) {
            return Some((index, audio));
        }
        for url in &clip.sources {
            let Some(wait) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            if !url.starts_with(COMMONS) {
                continue;
            }
            let fetch = || -> Result<Vec<u8>> {
                let mut response = CLIENT
                    .get(url)
                    .header("Accept-Encoding", "identity")
                    .config()
                    .timeout_global(Some(wait))
                    .build()
                    .call()?;
                ensure!(response.status().is_success(), "recording unavailable");
                Ok(response
                    .body_mut()
                    .with_config()
                    .limit(MAX_BYTES)
                    .read_to_vec()?)
            };
            if let Ok(bytes) = fetch()
                && let Some(audio) = decode(&bytes)
            {
                if let Some(path) = &path {
                    let _ = store(path, &bytes);
                }
                return Some((index, audio));
            }
        }
    }
    None
}
