use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use dfine::{Dictionary, Language, import};
use flate2::bufread::MultiGzDecoder;
use tempfile::NamedTempFile;

const PACK_URL: &str =
    "https://github.com/Kevin-Ebrahim/dfine/releases/download/dictionary-v1/english.sqlite3.gz";

const SPANISH_SOURCE: &str =
    "https://kaikki.org/dictionary/Spanish/kaikki.org-dictionary-Spanish.jsonl.gz";

pub fn data_dir() -> Option<PathBuf> {
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|p| p.join(".local/share")))?;
    Some(data.join("dfine"))
}

fn installed_path(lang: Language) -> Option<PathBuf> {
    data_dir().map(|p| p.join(lang.pack()))
}

pub fn locate(explicit: Option<PathBuf>, lang: Language) -> Result<PathBuf> {
    if let Some(path) = explicit.or_else(|| env::var_os("DFINE_DICTIONARY").map(PathBuf::from)) {
        return Ok(path);
    }
    if let Some(path) = installed_path(lang)
        && path.try_exists()?
    {
        return Ok(path);
    }
    let portable = env::current_exe()?.with_file_name(lang.pack());
    if portable.try_exists()? {
        return Ok(portable);
    }
    bail!(
        "no {} dictionary installed. Run dfine --lang {} --install",
        lang.name(),
        lang.code()
    )
}

pub fn install(source: Option<&Path>, lang: Language) -> Result<Option<PathBuf>> {
    if let Some(source) = source {
        if let Some(url) = source
            .to_str()
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
        {
            return download(url, lang);
        }
        return install_file(source, lang).map(Some);
    }
    let exe = env::current_exe()?;
    for filename in [format!("{}.gz", lang.pack()), lang.pack().into()] {
        let pack = exe.with_file_name(filename);
        if pack.try_exists()? {
            let size = fs::metadata(&pack)?.len();
            if !confirm("Install", &pack.display().to_string(), Some(size))? {
                return Ok(None);
            }
            return install_file(&pack, lang).map(Some);
        }
    }
    download(
        if lang == Language::Spanish {
            SPANISH_SOURCE
        } else {
            PACK_URL
        },
        lang,
    )
}

fn confirm(action: &str, source: &str, bytes: Option<u64>) -> Result<bool> {
    let size = match bytes {
        Some(n) if n < 1024 * 1024 => format!("{n} bytes"),
        Some(n) => format!("{:.1} MiB", n as f64 / (1024.0 * 1024.0)),
        None => "size unavailable".to_owned(),
    };
    eprint!("{action} {source} ({size})? [y/N] ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn download(url: &str, lang: Language) -> Result<Option<PathBuf>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into();
    let size = match agent.head(url).header("Accept-Encoding", "identity").call() {
        Ok(response) => content_length(response.headers())?,
        Err(ureq::Error::StatusCode(404)) if url == PACK_URL => bail!(
            "no published English pack is available. Use dfine --install PATH with a local pack. Build instructions: https://github.com/Kevin-Ebrahim/dfine#build-a-full-pack"
        ),
        Err(ureq::Error::StatusCode(405 | 501)) => None,
        Err(err) => {
            return Err(err).with_context(|| format!(
                "checking pack download. Install a local pack with dfine --lang {} --install PATH", lang.code()
            ));
        }
    };
    if !confirm("Download", url, size)? {
        return Ok(None);
    }
    let mut response = agent
        .get(url)
        .header("Accept-Encoding", "identity")
        .call()
        .context("downloading dictionary")?;
    let received_size = content_length(response.headers())?;
    if let (Some(expected), Some(actual)) = (size, received_size) {
        ensure!(
            expected == actual,
            "pack size changed before download; run the install again"
        );
    }
    eprintln!("Downloading dictionary…");
    let expected = size.or(received_size);
    if url == SPANISH_SOURCE {
        let modified = response
            .headers()
            .get("last-modified")
            .and_then(|v| v.to_str().ok())
            .map_or_else(
                || "Kaikki Spanish export".to_owned(),
                |v| format!("Kaikki export dated {v}"),
            );
        let mut source = NamedTempFile::new()?;
        let mut input = response
            .body_mut()
            .as_reader()
            .take(expected.unwrap_or(u64::MAX).saturating_add(1));
        let received = io::copy(&mut input, source.as_file_mut())?;
        ensure!(
            expected.is_none_or(|n| n == received),
            "download size differs from the advertised size"
        );
        let destination = installed_path(lang).context("cannot locate the user data directory")?;
        eprintln!("Building Spanish dictionary…");
        import::build(source.path(), &destination, &modified, lang)?;
        return Ok(Some(destination));
    }
    install_stream(response.body_mut().as_reader(), expected, lang)
        .context("installing downloaded pack")
        .map(Some)
}

fn content_length(headers: &ureq::http::HeaderMap) -> Result<Option<u64>> {
    headers
        .get("content-length")
        .map(|value| Ok(value.to_str()?.parse()?))
        .transpose()
}

fn install_file(source: &Path, lang: Language) -> Result<PathBuf> {
    let file = File::open(source).with_context(|| format!("opening {}", source.display()))?;
    install_stream(file, None, lang)
        .with_context(|| format!("installing pack {}", source.display()))
}

fn install_stream(
    input: impl Read,
    expected_bytes: Option<u64>,
    lang: Language,
) -> Result<PathBuf> {
    let destination =
        installed_path(lang).context("cannot locate the user data directory; set XDG_DATA_HOME")?;
    // One extra byte distinguishes a growing download from an exact match.
    let limit = expected_bytes.unwrap_or(u64::MAX).saturating_add(1);
    let mut source = input.take(limit);
    let mut input = BufReader::new(&mut source);
    let parent = destination.parent().context("missing pack directory")?;
    fs::create_dir_all(parent)?;
    let mut tmp = NamedTempFile::new_in(parent)?;
    if input.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
        io::copy(&mut MultiGzDecoder::new(input), tmp.as_file_mut())?;
    } else {
        io::copy(&mut input, tmp.as_file_mut())?;
    }
    if let Some(expected) = expected_bytes {
        ensure!(
            limit - source.limit() == expected,
            "download size differs from the advertised pack size"
        );
    }
    Dictionary::open_for(tmp.path(), lang)
        .and_then(|dict| dict.check_integrity())
        .context("invalid dictionary pack")?;
    tmp.as_file().sync_all()?;
    tmp.persist(&destination)?;
    Ok(destination)
}
