use std::sync::{Arc, Mutex, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use dfine::Language;

use crate::speech::recordings::discover;
use crate::wiktionary::Recordings;

#[derive(Default)]
pub(super) struct Preloader {
    worker: Option<mpsc::Sender<Weak<Lookup>>>,
    entries: Vec<Weak<Lookup>>,
}

impl Preloader {
    #[cfg(test)]
    pub(super) fn observed() -> (Self, mpsc::Receiver<Weak<Lookup>>) {
        let (worker, jobs) = mpsc::channel();
        (
            Self {
                worker: Some(worker),
                ..Self::default()
            },
            jobs,
        )
    }

    pub fn prepare(&mut self, language: Language, word: &str) -> Arc<Lookup> {
        self.entries.retain(|entry| entry.strong_count() > 0);
        let lookup = self
            .entries
            .iter()
            .filter_map(Weak::upgrade)
            .find(|entry| entry.language == language && entry.word == word)
            .unwrap_or_else(|| {
                let entry = Arc::new(Lookup {
                    language,
                    word: word.to_owned(),
                    state: Mutex::new(State::Queued),
                });
                self.entries.push(Arc::downgrade(&entry));
                entry
            });
        self.schedule(&lookup);
        lookup
    }

    pub fn schedule(&mut self, lookup: &Arc<Lookup>) {
        let worker = self.worker.get_or_insert_with(|| {
            let (send, jobs) = mpsc::channel::<Weak<Lookup>>();
            thread::spawn(move || {
                while let Ok(first) = jobs.recv() {
                    // Skip entries the reader has already passed while a request was in flight.
                    let latest = std::iter::once(first)
                        .chain(jobs.try_iter())
                        .filter_map(|job| job.upgrade())
                        .last();
                    if let Some(job) = latest
                        && job.claim(false)
                    {
                        job.fetch();
                    }
                }
            });
            send
        });
        let _ = worker.send(Arc::downgrade(lookup));
    }
}

enum State {
    Queued,
    Loading,
    Ready(Arc<Recordings>),
    Failed(Instant),
}

pub(super) struct Lookup {
    language: Language,
    word: String,
    state: Mutex<State>,
}

impl Lookup {
    pub fn local(language: Language, word: &str) -> Arc<Self> {
        Arc::new(Self {
            language,
            word: word.to_owned(),
            state: Mutex::new(State::Ready(Arc::default())),
        })
    }

    fn claim(&self, retry: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        // If preparation just failed, Listen can use the offline voice immediately.
        let retry_due =
            retry && matches!(*state, State::Failed(at) if at.elapsed() >= Duration::from_secs(5));
        if matches!(*state, State::Queued) || retry_due {
            *state = State::Loading;
            true
        } else {
            false
        }
    }

    fn fetch(&self) {
        let result = discover(self.language, &self.word, |stale| {
            *self.state.lock().unwrap() = State::Ready(stale);
        });
        *self.state.lock().unwrap() =
            result.map_or_else(|| State::Failed(Instant::now()), State::Ready);
    }

    pub fn listen(self: &Arc<Self>) {
        // An explicit Listen can jump ahead of a different entry's background request.
        if self.claim(true) {
            let lookup = Arc::clone(self);
            thread::spawn(move || lookup.fetch());
        }
    }

    pub fn ready(&self) -> Option<Arc<Recordings>> {
        match &*self.state.lock().unwrap() {
            State::Ready(recordings) => Some(Arc::clone(recordings)),
            State::Failed(_) => Some(Arc::default()),
            State::Queued | State::Loading => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisiting_a_word_shares_its_pending_recordings_within_one_language() {
        let (mut preloader, _jobs) = Preloader::observed();
        let spanish = preloader.prepare(Language::Spanish, "pie");
        assert!(spanish.claim(false));

        let english = preloader.prepare(Language::English, "pie");
        let revisited = preloader.prepare(Language::Spanish, "pie");
        assert!(!revisited.claim(true));
        assert!(english.claim(true));

        let recordings = Arc::new(Recordings::default());
        *spanish.state.lock().unwrap() = State::Ready(Arc::clone(&recordings));
        assert!(Arc::ptr_eq(&revisited.ready().unwrap(), &recordings));
        assert!(english.ready().is_none());
    }
}
