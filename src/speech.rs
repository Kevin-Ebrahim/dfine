pub mod ipa;

use dfine::Language;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{env, path::PathBuf};

use anyhow::{Context, Result, ensure};
use flite_rs::Engine;
use rodio::buffer::SamplesBuffer;
use rodio::cpal::Sample;
use rodio::source::EmptyCallback;
use rodio::{ChannelCount, CpalErrorKind, DeviceSinkBuilder, Player, SampleRate};

fn english_audio(word: &str, ipa: Option<&str>) -> Result<(u32, Vec<i16>)> {
    let mut voice = Engine::try_new().context("could not load the English voice")?;
    voice.select_voice("slt");
    let audio = match ipa {
        Some(transcription) => {
            let phones = ipa::phones(transcription)
                .with_context(|| format!("unsupported English transcription {transcription:?}"))?;
            voice.synthesize_phones(&phones)
        }
        None => voice.synthesize(word),
    };
    Ok((audio.sample_rate, audio.samples))
}

fn spanish_engine() -> Result<PathBuf> {
    let exe = env::current_exe()?;
    let name = format!("espeak-ng{}", env::consts::EXE_SUFFIX);
    let portable = exe.with_file_name(&name);
    if portable.is_file() {
        return Ok(portable);
    }
    env::var_os("PATH")
        .and_then(|paths| {
            env::split_paths(&paths)
                .map(|p| p.join(&name))
                .find(|p| p.is_file())
        })
        .context("install espeak-ng for offline Spanish pronunciation")
}

pub fn output_hint(language: Language) -> &'static str {
    if language == Language::Spanish && spanish_engine().is_err() {
        "Install espeak-ng"
    } else {
        "Check audio output"
    }
}

fn spanish_audio(word: &str) -> Result<(u32, Vec<i16>)> {
    let engine = spanish_engine()?;
    let mut cmd = Command::new(&engine);
    if let Some(dir) = engine.parent()
        && dir.join("espeak-ng-data").is_dir()
    {
        cmd.arg(format!("--path={}", dir.display()));
    }
    let output = cmd
        .args(["-v", "es-419", "--stdout", "--", word])
        .output()
        .context("starting the Spanish voice")?;
    ensure!(
        output.status.success(),
        "Spanish voice failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let wav =
        hound::WavReader::new(output.stdout.as_slice()).context("reading Spanish speech audio")?;
    let spec = wav.spec();
    ensure!(
        spec.channels == 1
            && spec.bits_per_sample == 16
            && spec.sample_format == hound::SampleFormat::Int,
        "unexpected Spanish voice audio format"
    );
    // eSpeak uses a placeholder data length when writing WAV to a pipe.
    let declared = wav.len() as usize;
    let (frames, _) = wav.into_inner().as_chunks::<2>();
    let samples = frames
        .iter()
        .take(declared)
        .map(|&p| i16::from_le_bytes(p))
        .collect();
    Ok((spec.sample_rate, samples))
}

pub fn say(lang: Language, word: &str, ipa: Option<&str>) -> Result<()> {
    let (rate, samples) = match lang {
        Language::English => english_audio(word, ipa)?,
        Language::Spanish => {
            ensure!(ipa.is_none(), "--ipa is available for the English voice");
            spanish_audio(word)?
        }
    };
    ensure!(
        samples.iter().any(|&sample| sample != 0),
        "no spoken form for {word:?}"
    );
    let samples: Vec<_> = samples.into_iter().map(f32::from_sample).collect();
    let rate = SampleRate::new(rate).context("voice returned an invalid sample rate")?;
    let clip = SamplesBuffer::new(ChannelCount::MIN, rate, samples);

    let (finished, outcome) = mpsc::sync_channel(1);
    let failed = finished.clone();
    let mut output = DeviceSinkBuilder::from_default_device()
        .and_then(|device| {
            device
                .with_error_callback(move |err| {
                    if !matches!(
                        err.kind(),
                        CpalErrorKind::DeviceChanged
                            | CpalErrorKind::RealtimeDenied
                            | CpalErrorKind::Xrun
                    ) {
                        let _ = failed.try_send(Err(err));
                    }
                })
                .open_sink_or_fallback()
        })
        .context("could not open the default audio output")?;
    output.log_on_drop(false);
    let player = Player::connect_new(output.mixer());
    player.append(clip);
    player.append(EmptyCallback::new(Box::new(move || {
        let _ = finished.try_send(Ok(()));
    })));
    outcome.recv().context("audio output closed")??;
    Ok(())
}

#[derive(Default)]
pub enum Playback {
    #[default]
    Idle,
    Playing(Child),
    Failed(Instant),
}

impl Playback {
    pub fn toggle(&mut self, lang: Language, word: &str, ipa: Option<&str>) {
        if matches!(self, Self::Playing(_)) {
            *self = Self::Idle;
            return;
        }
        let child = env::current_exe().and_then(|exe| {
            let mut command = Command::new(exe);
            command.args(["--lang", lang.code(), "--say"]);
            if let Some(ipa) = ipa {
                command.arg("--ipa").arg(ipa);
            }
            command
                .args(["--", word])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        });
        *self = child.map_or_else(|_| Self::failed(), Self::Playing);
    }

    fn failed() -> Self {
        Self::Failed(Instant::now() + Duration::from_secs(3))
    }

    pub fn refresh(&mut self) -> Option<Duration> {
        if let Self::Playing(child) = self {
            *self = match child.try_wait() {
                Ok(None) => return Some(Duration::from_millis(75)),
                Ok(Some(status)) if status.success() => Self::Idle,
                _ => Self::failed(),
            };
        }
        if let Self::Failed(until) = self {
            if let Some(remaining) = until.checked_duration_since(Instant::now()) {
                return Some(remaining);
            }
            *self = Self::Idle;
        }
        None
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        if let Self::Playing(child) = self {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
