use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use dfine::{Dictionary, PACK_FILENAME};
use flate2::bufread::MultiGzDecoder;
use tempfile::NamedTempFile;

fn installed_path() -> Option<PathBuf> {
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|p| p.join(".local/share")))?;
    Some(data.join("dfine").join(PACK_FILENAME))
}

pub fn locate(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = explicit.or_else(|| env::var_os("DFINE_DICTIONARY").map(PathBuf::from)) {
        return Ok(path);
    }
    if let Some(path) = installed_path()
        && path.try_exists()?
    {
        return Ok(path);
    }
    let portable = env::current_exe()?.with_file_name(PACK_FILENAME);
    if portable.try_exists()? {
        return Ok(portable);
    }
    bail!("no dictionary installed. Use dfine --install PACK or dfine --dictionary PATH WORD")
}

pub fn install(source: &Path) -> Result<PathBuf> {
    let destination =
        installed_path().context("cannot locate the user data directory; set XDG_DATA_HOME")?;
    let mut input = BufReader::new(
        File::open(source).with_context(|| format!("opening {}", source.display()))?,
    );
    let parent = destination.parent().context("missing pack directory")?;
    fs::create_dir_all(parent)?;
    let mut tmp = NamedTempFile::new_in(parent)?;
    if input.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
        io::copy(&mut MultiGzDecoder::new(input), tmp.as_file_mut())?;
    } else {
        io::copy(&mut input, tmp.as_file_mut())?;
    }
    Dictionary::open(tmp.path())
        .and_then(|dict| dict.check_integrity())
        .with_context(|| format!("invalid dictionary pack {}", source.display()))?;
    tmp.as_file().sync_all()?;
    tmp.persist(&destination)?;
    Ok(destination)
}
