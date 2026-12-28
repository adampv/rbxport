//! The iPad's sound output: upstream's device sink, opened inside Apple's audio session.
//!
//! Upstream starts its stream once and never starts it again. iPadOS stops that stream for a call, for
//! another app's sound and when the app is suspended, and Apple does not promise to say when that is over.
//! So each of those closes the stream here and reports it lost. Upstream's own recovery (#773) then opens
//! a new one at the next Play, and the interface puts the track back where it was.
//!
//! The Swift side is `AudioSession.swift`.
#![allow(unsafe_code, reason = "three calls into Swift and one out of it")]

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use rbl_deck::{AudioHealth, CpalSink, Deck, DeckError, Render, Result, Sink, StreamWish};
use tauri::{AppHandle, Manager, Runtime};

use crate::player::{start_ticker, Player};
use crate::preview::Preview;

/// Same numbers as in `AudioSession.swift`.
const SOUND_TAKEN: i32 = 1;
const HEADPHONES_LEFT: i32 = 2;
const LEFT_APP: i32 = 3;
const RETURNED: i32 = 4;

unsafe extern "C" {
    safe fn rbx_ipad_audio_install();
    /// 0, or Apple's error code.
    safe fn rbx_ipad_audio_open() -> i32;
    safe fn rbx_ipad_audio_close();
}

/// Upstream's sink, which can be closed while the engine still holds it.
struct IpadSink {
    stream: Mutex<Option<Arc<dyn Sink>>>,
    rate: u32,
}

/// The two engines that make sound: the decks and the browser's preview.
trait Decks: Send + Sync {
    fn pause(&self);
    fn sounding(&self) -> bool;
}

static OPEN: Mutex<Vec<Weak<IpadSink>>> = Mutex::new(Vec::new());
static DECKS: OnceLock<Box<dyn Decks>> = OnceLock::new();
static AWAY: AtomicBool = AtomicBool::new(false);

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl IpadSink {
    fn stream(&self) -> Option<Arc<dyn Sink>> {
        lock(&self.stream).clone()
    }
}

impl Sink for IpadSink {
    fn health(&self) -> AudioHealth {
        self.stream().map(|s| s.health()).unwrap_or_default()
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn start(&self) -> Result<()> {
        self.stream().map_or(Ok(()), |s| s.start())
    }
    fn stop(&self) -> Result<()> {
        self.stream().map_or(Ok(()), |s| s.stop())
    }
    fn lost(&self) -> bool {
        self.stream().is_none_or(|s| s.lost())
    }
}

impl<R: Runtime> Decks for AppHandle<R> {
    fn pause(&self) {
        self.state::<Arc<Preview>>().stop();
        if let Some(engine) = self.state::<Arc<Player>>().opened() {
            engine.pause(Deck::A);
            engine.pause(Deck::B);
            // The interface follows the tick, so one more has to go out.
            start_ticker(self);
        }
    }
    fn sounding(&self) -> bool {
        let engines = [self.state::<Arc<Player>>().opened(), self.state::<Arc<Preview>>().opened()];
        engines.iter().flatten().any(|engine| engine.any_sounding())
    }
}

/// Called once at start.
pub fn install<R: Runtime>(app: &AppHandle<R>) {
    let _ = DECKS.set(Box::new(app.clone()));
    rbx_ipad_audio_install();
}

/// Opens the output for upstream's `Player`. iPadOS chooses where the sound goes, so the device is ignored.
pub fn open(render: Render, _device: Option<String>, wish: StreamWish) -> Result<Arc<dyn Sink>> {
    let code = rbx_ipad_audio_open();
    if code != 0 {
        return Err(DeckError::Device(format!("iPadOS did not give this app the sound output ({code})")));
    }
    Ok(closable(Arc::new(CpalSink::open_with(render, None, wish)?)))
}

/// Makes a stream closable from outside the engine.
pub fn closable(stream: Arc<dyn Sink>) -> Arc<dyn Sink> {
    let sink = Arc::new(IpadSink { rate: stream.sample_rate(), stream: Mutex::new(Some(stream)) });
    let mut open = lock(&OPEN);
    open.retain(|held| held.strong_count() > 0);
    open.push(Arc::downgrade(&sink));
    sink
}

fn close() {
    let open: Vec<_> = lock(&OPEN).drain(..).filter_map(|held| held.upgrade()).collect();
    for sink in open {
        drop(lock(&sink.stream).take());
    }
    rbx_ipad_audio_close();
}

/// Called by `AudioSession.swift`, never on the main thread.
#[unsafe(no_mangle)]
pub extern "C" fn rbx_ipad_audio_event(kind: i32) {
    let Some(decks) = DECKS.get() else { return };
    match kind {
        SOUND_TAKEN => {
            decks.pause();
            close();
        }
        HEADPHONES_LEFT => decks.pause(),
        LEFT_APP => {
            AWAY.store(true, SeqCst);
            // Upstream's stream runs on silence after the last track. In the background iPadOS would count
            // that as playing and never let the app sleep.
            std::thread::spawn(move || {
                while AWAY.load(SeqCst) && decks.sounding() {
                    std::thread::sleep(Duration::from_millis(500));
                }
                if AWAY.load(SeqCst) {
                    close();
                }
            });
        }
        RETURNED => AWAY.store(false, SeqCst),
        _ => {}
    }
}
