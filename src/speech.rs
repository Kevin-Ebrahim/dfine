pub mod ipa;
pub mod recordings;

use dfine::Language;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{env, path::PathBuf};

use crate::wiktionary::Recording;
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
        .args(["-v", "es", "--stdout", "--", word])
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

fn voice(lang: Language, word: &str, ipa: Option<&str>) -> Result<SamplesBuffer> {
    let (rate, samples) = match lang {
        Language::English => english_audio(word, ipa)?,
        Language::Spanish => spanish_audio(word)?,
    };
    ensure!(
        samples.iter().any(|&sample| sample != 0),
        "no spoken form for {word:?}"
    );
    let samples: Vec<_> = samples.into_iter().map(f32::from_sample).collect();
    let rate = SampleRate::new(rate).context("voice returned an invalid sample rate")?;
    Ok(SamplesBuffer::new(ChannelCount::MIN, rate, samples))
}

pub fn say(
    lang: Language,
    word: &str,
    ipa: Option<&str>,
    clips: &[Recording],
) -> Result<Option<String>> {
    let (clip, notice) = match recordings::audio(clips) {
        Some((index, audio)) => (
            audio,
            (index > 0).then(|| format!("Played {}", clips[index].label())),
        ),
        None => (voice(lang, word, ipa)?, Some("Played offline voice".into())),
    };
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
    // The mixer reads the first sample rate as soon as the queue is attached.
    let (player, queue) = Player::new();
    player.append(clip);
    player.append(EmptyCallback::new(Box::new(move || {
        let _ = finished.try_send(Ok(()));
    })));
    output.mixer().add(queue);
    outcome.recv().context("audio output closed")??;
    Ok(notice)
}

#[derive(Default)]
pub enum Playback {
    #[default]
    Idle,
    Playing(Child),
    Notice(String, Instant),
    Failed(Instant),
}

impl Playback {
    pub fn toggle(
        &mut self,
        lang: Language,
        word: &str,
        ipa: Option<&str>,
        clips: Option<&[Recording]>,
    ) {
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
            let mut child = command
                .arg("--audio-selection")
                .args(["--", word])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let input = child.stdin.take().expect("piped playback input");
            if let Err(error) = serde_json::to_writer(input, &clips) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.into());
            }
            Ok(child)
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
                Ok(Some(status)) if status.success() => {
                    let mut notice = String::new();
                    if let Some(pipe) = child.stdout.take() {
                        let _ = pipe.take(1024).read_to_string(&mut notice);
                    }
                    if notice.trim().is_empty() {
                        Self::Idle
                    } else {
                        Self::Notice(
                            notice.trim().into(),
                            Instant::now() + Duration::from_secs(3),
                        )
                    }
                }
                _ => Self::failed(),
            };
        }
        if let Self::Failed(until) | Self::Notice(_, until) = self {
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
