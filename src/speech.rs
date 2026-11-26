pub mod ipa;

use std::env;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use flite_rs::Engine;
use rodio::buffer::SamplesBuffer;
use rodio::cpal::Sample;
use rodio::source::EmptyCallback;
use rodio::{ChannelCount, CpalErrorKind, DeviceSinkBuilder, Player, SampleRate};

pub fn say(word: &str, ipa: Option<&str>) -> Result<()> {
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
    ensure!(
        audio.samples.iter().any(|&sample| sample != 0),
        "no spoken form for {word:?}"
    );
    let samples: Vec<_> = audio.samples.into_iter().map(f32::from_sample).collect();
    let clip = SamplesBuffer::new(
        ChannelCount::MIN,
        SampleRate::new(audio.sample_rate).unwrap(),
        samples,
    );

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
    pub fn toggle(&mut self, word: &str, ipa: Option<&str>) {
        if matches!(self, Self::Playing(_)) {
            *self = Self::Idle;
            return;
        }
        let child = env::current_exe().and_then(|exe| {
            let mut command = Command::new(exe);
            command.arg("--say");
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
