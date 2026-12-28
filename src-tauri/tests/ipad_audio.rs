// Runs upstream's real Player, Preview and engine against a stream that behaves like cpal 0.18.2 on iOS.
#![allow(unused, dead_code, unsafe_code, clippy::all, clippy::pedantic, clippy::unwrap_used)]
mod player { pub use rbxport_lib::player::*; }
mod preview { pub use rbxport_lib::preview::*; }
#[path = "../src/mobile/audio.rs"] mod audio;

use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst}};
use std::time::{Duration, Instant};
use rbl_deck::{Deck, NullSink, Render, Sink, StreamWish};
use rbxport_lib::{player::Player, preview::Preview};
use tauri::{Listener, Manager};

#[unsafe(no_mangle)] pub extern "C" fn rbx_ipad_audio_open() -> i32 { 0 }
#[unsafe(no_mangle)] pub extern "C" fn rbx_ipad_audio_close() {}
#[unsafe(no_mangle)] pub extern "C" fn rbx_ipad_audio_install() {}

/// Upstream's CpalSink on cpal's iOS stream, reduced to the parts that matter here (dead_play.rs runs the original text):
/// start() only turns rendering on; the unit is started once; an interruption stops the unit and reports nothing.
struct AppleLike { inner: NullSink, unit_runs: AtomicBool, closed: Arc<AtomicUsize> }
impl AppleLike {
    fn interruption_began(&self) { self.unit_runs.store(false, SeqCst); }
    fn pull(&self, frames: usize) -> f32 {
        if !self.unit_runs.load(SeqCst) { return 0.0; }
        self.inner.pull(frames).iter().fold(0.0_f32, |m, s| m.max(s.abs()))
    }
}
impl Drop for AppleLike { fn drop(&mut self) { self.closed.fetch_add(1, SeqCst); } }
impl Sink for AppleLike {
    fn sample_rate(&self) -> u32 { self.inner.sample_rate() }
    fn start(&self) -> rbl_deck::Result<()> { self.inner.start() }
    fn stop(&self) -> rbl_deck::Result<()> { self.inner.stop() }
}
type Opened = Arc<Mutex<Vec<std::sync::Weak<AppleLike>>>>;

fn opener(opened: &Opened, closed: &Arc<AtomicUsize>, ipad: bool) -> rbxport_lib::player::SinkOpener {
    let (opened, closed) = (Arc::clone(opened), Arc::clone(closed));
    Box::new(move |render: Render, _d, _w: StreamWish| {
        let s = Arc::new(AppleLike { inner: NullSink::new(48_000, render), unit_runs: AtomicBool::new(true), closed: Arc::clone(&closed) });
        opened.lock().unwrap().push(Arc::downgrade(&s));
        Ok(if ipad { audio::closable(s) } else { s as Arc<dyn Sink> })
    })
}
fn tone(dir: &std::path::Path) -> std::path::PathBuf {
    let (rate, secs) = (44_100_u32, 20_u32); let n = rate * secs; let mut b = Vec::new();
    b.extend(b"RIFF"); b.extend((36 + n * 4).to_le_bytes()); b.extend(b"WAVEfmt "); b.extend(16_u32.to_le_bytes());
    b.extend(1_u16.to_le_bytes()); b.extend(2_u16.to_le_bytes()); b.extend(rate.to_le_bytes()); b.extend((rate * 4).to_le_bytes());
    b.extend(4_u16.to_le_bytes()); b.extend(16_u16.to_le_bytes()); b.extend(b"data"); b.extend((n * 4).to_le_bytes());
    for i in 0..n { let v = ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 16000.0) as i16; b.extend(v.to_le_bytes()); b.extend(v.to_le_bytes()); }
    let p = dir.join("tone.wav"); std::fs::write(&p, b).unwrap(); p
}
fn latest(o: &Opened) -> Option<Arc<AppleLike>> { o.lock().unwrap().last().and_then(|w| w.upgrade()) }
/// Pulls about a second and returns the loudest sample.
fn listen(o: &Opened) -> f32 { let mut m = 0.0_f32; for _ in 0..94 { if let Some(s) = latest(o) { m = m.max(s.pull(512)); } std::thread::sleep(Duration::from_millis(3)); } m }
fn load(engine: &rbl_deck::Engine, p: &std::path::Path, id: u64) { engine.load_as(Deck::A, &p.to_path_buf(), id); let t = Instant::now(); while !(engine.snapshot().a.loaded && engine.snapshot().a.load_id == id) { assert!(t.elapsed() < Duration::from_secs(8)); std::thread::sleep(Duration::from_millis(5)); } }

fn run(ipad: bool) {
    let name = if ipad { "with audio.rs" } else { "upstream alone" };
    let dir = std::env::temp_dir().join(format!("ipad-audio-{}-{ipad}", std::process::id())); std::fs::create_dir_all(&dir).unwrap(); let file = tone(&dir);
    let opened: Opened = Arc::default(); let closed = Arc::new(AtomicUsize::new(0));
    let app = tauri::test::mock_app(); let h = app.handle().clone();
    app.manage(Arc::new(Player::with_sink(opener(&opened, &closed, ipad)))); app.manage(Arc::new(Preview::with_sink(opener(&opened, &closed, ipad))));
    let resets = Arc::new(AtomicUsize::new(0)); let r = Arc::clone(&resets); app.listen("deck:reset", move |_| { r.fetch_add(1, SeqCst); });
    if ipad { audio::install(&h); }
    let player = Arc::clone(&*app.state::<Arc<Player>>());

    let engine = player.engine(&h).unwrap(); load(&engine, &file, 1); engine.play(Deck::A);
    println!("[{name}] 1 playing            loudest {:.2}  position {}", listen(&opened), engine.snapshot().a.position_frames);
    let at = engine.snapshot().a.position_frames;
    engine.mixer().set_crossfade(0.25); engine.mixer().channels[0].set_kill(rbl_deck::Band::High, true); engine.mixer().channels[1].set_trim(1.5); engine.set_metronome(Deck::B, true);
    if let Some(s) = latest(&opened) { s.interruption_began(); }
    if ipad { audio::rbx_ipad_audio_event(1); }
    println!("[{name}] 2 interrupted        loudest {:.2}  shown as playing {}  streams closed {}", listen(&opened), engine.snapshot().a.playing, closed.load(SeqCst));
    // The person comes back and presses Play (after Pause, where the button still says playing). This is what deck_play does.
    engine.pause(Deck::A); drop(engine);
    std::thread::sleep(Duration::from_millis(50));
    let engine = player.engine(&h).unwrap(); engine.play(Deck::A); std::thread::sleep(Duration::from_millis(50));
    println!("[{name}] 3 Play pressed       resets sent to the interface {}  streams opened {}", resets.load(SeqCst), opened.lock().unwrap().len());
    if resets.load(SeqCst) > 0 { load(&engine, &file, 2); engine.seek_ms(Deck::A, at as f64 / 48.0); engine.play(Deck::A); } // what usePlayback.ts does on deck:reset
    let loud = listen(&opened);
    println!("[{name}] 4 after that         loudest {:.2}  position moved {}", loud, engine.snapshot().a.position_frames as i64 - at as i64);
    if ipad {
        let mixer = engine.mixer(); // The interface does not send these again.
        assert_eq!((mixer.crossfade(), mixer.channels[0].killed(rbl_deck::Band::High), mixer.channels[1].trim(), engine.metronome_on(Deck::B)), (0.25, true, 1.5, true));
        assert!(loud > 0.3, "sound is back"); let before = opened.lock().unwrap().len();
        audio::rbx_ipad_audio_event(2); let quiet = { listen(&opened); listen(&opened) };
        println!("[{name}] 5 headphones pulled  loudest {:.2}  shown as playing {}", quiet, engine.snapshot().a.playing);
        engine.play(Deck::A); println!("[{name}] 6 Play pressed       loudest {:.2}  streams opened {} (was {before})", listen(&opened), opened.lock().unwrap().len());
        // The browser's preview is a second engine behind the same opener.
        let preview = Arc::clone(&*app.state::<Arc<Preview>>()); preview.play(&h, &player, "t", &file, 3000.0).unwrap();
        println!("[{name}] 7 preview            loudest {:.2}  playing {}  deck playing {}", listen(&opened), preview.state().playing, engine.snapshot().a.playing);
        audio::rbx_ipad_audio_event(1); println!("[{name}] 8 taken again        preview playing {}", preview.state().playing);
        preview.play(&h, &player, "t", &file, 3000.0).unwrap(); println!("[{name}] 9 preview tapped     loudest {:.2}  playing {}", listen(&opened), preview.state().playing);
        // Leaving the app: the output closes after ten silent seconds; with a track playing it runs on until that stops.
        preview.stop(); let before = closed.load(SeqCst); audio::rbx_ipad_audio_event(3); std::thread::sleep(Duration::from_millis(9000));
        let soon = closed.load(SeqCst) - before; std::thread::sleep(Duration::from_millis(1800)); let later = closed.load(SeqCst) - before;
        println!("[{name}] 10 left the app, quiet    streams closed after 9 s {soon}, after 11 s {later}"); assert!(soon == 0 && later > 0); audio::rbx_ipad_audio_event(4);
        let two_seconds = || std::thread::sleep(Duration::from_millis(2100)); // upstream's RECOVERY_BACKOFF
        preview.play(&h, &player, "t", &file, 3000.0).unwrap();
        println!("[{name}] 10b tapped within 2 s of the last rebuild  loudest {:.2} (upstream waits 2 s between rebuilds)", listen(&opened)); preview.stop(); two_seconds();
        preview.play(&h, &player, "t", &file, 3000.0).unwrap(); let before = closed.load(SeqCst);
        audio::rbx_ipad_audio_event(3); let heard = listen(&opened); let still = closed.load(SeqCst) - before; preview.stop(); std::thread::sleep(Duration::from_millis(700));
        println!("[{name}] 11 left while playing     loudest {heard:.2}  closed while playing {still}  closed after it stopped {}", closed.load(SeqCst) - before);
        audio::rbx_ipad_audio_event(4); two_seconds(); preview.play(&h, &player, "t", &file, 3000.0).unwrap(); let loud = listen(&opened); println!("[{name}] 12 back, preview tapped   loudest {loud:.2}"); assert!(heard > 0.3 && still == 0 && loud > 0.3);
    } else { assert!(loud < 0.001, "the fault: silent"); }
    let _ = std::fs::remove_dir_all(&dir);
}
#[test] fn upstream_alone_stays_silent_after_an_interruption() { run(false); }
#[test] fn with_the_ipad_file_the_next_play_is_heard_again() { run(true); }
