use std::borrow::Cow;
use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use dfine::{Dictionary, Language, import};
use flate2::bufread::MultiGzDecoder;
use tempfile::NamedTempFile;

const PACK_URL: &str =
    "https://github.com/Kevin-Ebrahim/dfine/releases/download/dictionary-v1/english.sqlite3.gz";

const ENGLISH_SOURCE: &str =
    "https://kaikki.org/dictionary/English/kaikki.org-dictionary-English.jsonl.gz";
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

pub fn dictionary_override(explicit: Option<PathBuf>) -> Option<PathBuf> {
    explicit.or_else(|| env::var_os("DFINE_DICTIONARY").map(PathBuf::from))
}

pub fn available(lang: Language) -> Result<Option<PathBuf>> {
    if let Some(path) = installed_path(lang)
        && path.try_exists()?
    {
        return Ok(Some(path));
    }
    let portable = env::current_exe()?.with_file_name(lang.pack());
    Ok(portable.try_exists()?.then_some(portable))
}

pub fn locate(explicit: Option<PathBuf>, lang: Language) -> Result<PathBuf> {
    if let Some(path) = dictionary_override(explicit) {
        return Ok(path);
    }
    available(lang)?.with_context(|| {
        format!(
            "no {} dictionary installed. Run dfine --lang {} --install",
            lang.name(),
            lang.code()
        )
    })
}

pub fn tui_language() -> Option<Language> {
    let code = fs::read_to_string(data_dir()?.join("tui-language")).ok()?;
    Language::ALL
        .into_iter()
        .find(|lang| lang.code() == code.trim())
}

pub fn remember_language(lang: Language) -> Result<()> {
    let dir = data_dir().context("cannot locate the user data directory")?;
    fs::create_dir_all(&dir)?;
    let mut tmp = NamedTempFile::new_in(&dir)?;
    writeln!(tmp, "{}", lang.code())?;
    tmp.persist(dir.join("tui-language"))?;
    Ok(())
}

enum Source {
    Local(PathBuf),
    Remote(ureq::Agent, String),
}

pub struct PackOffer {
    source: Source,
    bytes: Option<u64>,
    lang: Language,
}

impl PackOffer {
    pub fn prepare(lang: Language) -> Result<Self> {
        let exe = env::current_exe()?;
        for filename in [format!("{}.gz", lang.pack()), lang.pack().into()] {
            let pack = exe.with_file_name(filename);
            if pack.try_exists()? {
                return Ok(Self {
                    bytes: Some(fs::metadata(&pack)?.len()),
                    source: Source::Local(pack),
                    lang,
                });
            }
        }
        if lang == Language::Spanish {
            return Self::remote(lang, SPANISH_SOURCE);
        }
        match Self::remote(lang, PACK_URL) {
            Err(e)
                if matches!(
                    e.downcast_ref::<ureq::Error>(),
                    Some(ureq::Error::StatusCode(404))
                ) =>
            {
                Self::remote(lang, ENGLISH_SOURCE)
            }
            result => result,
        }
    }

    fn remote(lang: Language, url: &str) -> Result<Self> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build()
            .into();
        let bytes = match agent.head(url).header("Accept-Encoding", "identity").call() {
            Ok(response) => content_length(response.headers())?,
            Err(ureq::Error::StatusCode(405 | 501)) => None,
            Err(err) => return Err(err).context("checking dictionary download"),
        };
        Ok(Self {
            source: Source::Remote(agent, url.into()),
            bytes,
            lang,
        })
    }

    pub fn location(&self) -> Cow<'_, str> {
        match &self.source {
            Source::Local(path) => path.to_string_lossy(),
            Source::Remote(_, url) => url.as_str().into(),
        }
    }

    pub fn action(&self) -> &'static str {
        match self.source {
            Source::Local(_) => "Install",
            Source::Remote(..) => "Download",
        }
    }

    pub fn size(&self) -> String {
        match self.bytes {
            Some(n) if n < 1024 * 1024 => format!("{n} bytes"),
            Some(n) => format!("{:.1} MiB", n as f64 / (1024.0 * 1024.0)),
            None => "size unavailable".to_owned(),
        }
    }

    pub fn install(self, progress: impl FnMut(&str)) -> Result<PathBuf> {
        match self.source {
            Source::Local(path) => install_file(&path, self.lang),
            Source::Remote(agent, url) => download(agent, &url, self.bytes, self.lang, progress),
        }
    }
}

pub fn install(source: Option<&Path>, lang: Language) -> Result<Option<PathBuf>> {
    let offer = match source {
        Some(path) => match path
            .to_str()
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
        {
            Some(url) => PackOffer::remote(lang, url)?,
            None => return install_file(path, lang).map(Some),
        },
        None => PackOffer::prepare(lang)?,
    };
    eprint!(
        "{} {} ({})? [y/N] ",
        offer.action(),
        offer.location(),
        offer.size()
    );
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        return Ok(None);
    }
    offer.install(|message| eprintln!("{message}")).map(Some)
}

fn download(
    agent: ureq::Agent,
    url: &str,
    size: Option<u64>,
    lang: Language,
    mut progress: impl FnMut(&str),
) -> Result<PathBuf> {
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
    progress("Downloading dictionary…");
    let expected = size.or(received_size);
    if matches!(url, SPANISH_SOURCE | ENGLISH_SOURCE) {
        let modified = response
            .headers()
            .get("last-modified")
            .and_then(|v| v.to_str().ok())
            .map_or_else(
                || format!("Kaikki {} export", lang.name()),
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
        progress(&format!("Building {} dictionary…", lang.name()));
        import::build(source.path(), &destination, &modified, lang)?;
        return Ok(destination);
    }
    install_stream(response.body_mut().as_reader(), expected, lang)
        .context("installing downloaded pack")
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
