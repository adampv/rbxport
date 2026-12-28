//! A stand-in player for testing LINK on a device over a real network.
//!
//! `rbl-fakecdj` is the client half of a player and never announces itself,
//! so the link of the app under test stays on "Waiting for devices". This
//! tool adds the missing half: it announces a player, answers what a player
//! answers, then browses the library, reads a song and compares notes, the
//! way a deck does. It is not hardware emulation; a real player is still the
//! last word.
//!
//! On the computer, with the device on the same network:
//!
//! ```sh
//! cargo run --release -p rbl-link --example link_standin            # lists the interfaces
//! cargo run --release -p rbl-link --example link_standin -- en7     # runs the checks
//! cargo run --release -p rbl-link --example link_standin -- en7 --watch 120
//! ```
//!
//! `--watch` keeps reading the song like a playing deck and prints when the
//! device goes quiet and when it is back: switch apps or lock the screen
//! while it runs. `--load` waits for a track to be dropped onto the player
//! in the app. `--player N` picks another player number (4 by default).
//! rekordbox and rbxport must not be running on this computer: they hold the
//! same ports. It only reads; nothing is written to the library.
#![allow(
    clippy::pedantic,
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
// perf-ok: a tool run by hand, not shipped code; printing is its point.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rbl_dbserver::{kind, Argument};
use rbl_fakecdj::{database_port, mount, Database, RpcClient};
use rbl_link::Interface;
use rbl_nfs::xdr::{Reader, Writer};
use rbl_prolink::{DeviceType, KeepAlive, MAGIC};

const NAME: &str = "CDJ-3000";
const STATUS_PLAYING: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/cdj-status-playing-ours.bin"
));
const STATUS_EMPTY: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/cdj-status-empty.bin"
));
const QUIET: Duration = Duration::from_millis(200);
/// How long to wait for the app to answer our announcements.
const FIRST_HEARD: Duration = Duration::from_secs(40);

#[derive(Default)]
struct Heard {
    app: Option<(Ipv4Addr, u8, String)>,
    keep_alives: Vec<Instant>,
    statuses: Vec<Instant>,
    media: Option<(u32, u32)>,
    load: Option<u32>,
    kinds: BTreeMap<(u16, u8), u32>,
}

struct Player {
    number: u8,
    interface: Interface,
    heard: Mutex<Heard>,
    playing: AtomicU32,
    stop: AtomicBool,
}

struct Checks {
    failed: u32,
}

impl Checks {
    fn say(&mut self, ok: bool, what: &str, detail: &str) -> bool {
        println!("{} {what}: {detail}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            self.failed += 1;
        }
        ok
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .and_then(|v| v.parse::<u64>().ok())
    };
    let interfaces = rbl_link::interfaces();
    let Some(interface) = args
        .first()
        .and_then(|name| interfaces.iter().find(|i| &i.name == name))
        .cloned()
    else {
        println!("usage: link_standin <interface> [--player N] [--watch SECONDS] [--load]");
        for i in &interfaces {
            println!(
                "  {:<10} {}  broadcast {}",
                i.name,
                i.address,
                i.broadcast()
            );
        }
        std::process::exit(2);
    };
    let player = Arc::new(Player {
        number: value("--player").map_or(4, |n| n as u8),
        interface: interface.clone(),
        heard: Mutex::default(),
        playing: AtomicU32::new(0),
        stop: AtomicBool::new(false),
    });
    let announce = Arc::new(open(&interface, rbl_prolink::PORT_ANNOUNCE));
    let status = Arc::new(open(&interface, rbl_prolink::PORT_STATUS));
    println!(
        "player {} ({NAME}) on {} {}, announcing to {}",
        player.number,
        interface.name,
        interface.address,
        interface.broadcast()
    );
    let started = Instant::now();
    let threads = [
        spawn(&player, &announce, hear_announcements),
        spawn(&player, &status, hear_status),
        {
            let (player, announce, status) = (
                Arc::clone(&player),
                Arc::clone(&announce),
                Arc::clone(&status),
            );
            std::thread::spawn(move || speak(&player, &announce, &status))
        },
    ];

    let mut checks = Checks { failed: 0 };
    run(
        &player,
        &status,
        started,
        &mut checks,
        &args,
        value("--watch"),
    );
    player.stop.store(true, Ordering::Relaxed);
    for thread in threads {
        let _ = thread.join();
    }
    let heard = player.heard.lock().unwrap();
    let kinds: Vec<String> = heard
        .kinds
        .iter()
        .map(|((port, kind), n)| format!("{port}/{kind:#04x} x{n}"))
        .collect();
    println!("packets from the app: {}", kinds.join(", "));
    println!(
        "{}",
        if checks.failed == 0 {
            "ALL PASSED"
        } else {
            "SOMETHING FAILED"
        }
    );
    std::process::exit(i32::from(checks.failed > 0));
}

fn run(
    player: &Player,
    status: &UdpSocket,
    started: Instant,
    checks: &mut Checks,
    args: &[String],
    watch: Option<u64>,
) {
    // 1. The app hears a broadcast and answers with broadcasts of its own.
    let app = loop {
        if let Some(app) = player.heard.lock().unwrap().app.clone() {
            break app;
        }
        if started.elapsed() > FIRST_HEARD {
            checks.say(
                false,
                "seen on the network",
                "no rekordbox-type device answered. Is LINK on, is Local Network allowed, is it the same network?",
            );
            return;
        }
        std::thread::sleep(QUIET);
    };
    let (ip, number, name) = app;
    checks.say(
        true,
        "seen on the network",
        &format!(
            "{name:?} at {ip} as device {number}, {:.1} s after our first announcement",
            started.elapsed().as_secs_f32()
        ),
    );

    // 2. Its announcements and status keep coming.
    let from = Instant::now();
    std::thread::sleep(Duration::from_secs(10));
    {
        let heard = player.heard.lock().unwrap();
        let alive = heard.keep_alives.iter().filter(|t| **t >= from).count();
        let states = heard.statuses.iter().filter(|t| **t >= from).count();
        checks.say(
            (4..=7).contains(&alive),
            "announcements",
            &format!(
                "{alive} in 10 s (a player drops a device after three missed ones, 2 s apart)"
            ),
        );
        checks.say(
            (40..=60).contains(&states),
            "status broadcasts",
            &format!("{states} in 10 s (50 expected)"),
        );
    }

    // 3. The media query a player sends before it lists the source.
    status
        .send_to(&media_query(player, number), (ip, rbl_prolink::PORT_STATUS))
        .unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let media = player.heard.lock().unwrap().media;
    match media {
        Some((tracks, playlists)) => checks.say(
            true,
            "source offered",
            &format!("{tracks} tracks, {playlists} playlists"),
        ),
        None => checks.say(false, "source offered", "no answer to the media query"),
    };

    // 4. The library, as a player browses it.
    let song = match browse(player, ip) {
        Ok((song, lines)) => {
            for (what, detail) in lines {
                checks.say(true, what, &detail);
            }
            song
        }
        Err(e) => {
            checks.say(false, "browsing", &e.to_string());
            return;
        }
    };

    // 5. The file itself.
    let t = Instant::now();
    match read_song(ip, &song.path) {
        Ok(bytes) => {
            let seconds = t.elapsed().as_secs_f32();
            checks.say(
                bytes.len() as u64 == song.size && audio_kind(&bytes).is_some(),
                "song read over the network",
                &format!(
                    "{} bytes (the library says {}), {}, {:.1} MB/s, checksum {:016x}",
                    bytes.len(),
                    song.size,
                    audio_kind(&bytes).unwrap_or("not an audio file"),
                    bytes.len() as f32 / 1e6 / seconds.max(0.001),
                    fnv(&bytes)
                ),
            );
        }
        Err(e) => {
            checks.say(
                false,
                "song read over the network",
                &format!("{}: {e}", song.path),
            );
        }
    }

    // 6. What the app shows: this player, playing that song.
    player.playing.store(song.id, Ordering::Relaxed);
    println!(
        "LOOK  the app should now show player {} playing {:?} by {:?}",
        player.number, song.title, song.artist
    );

    // 7. A track dropped onto this player in the app.
    if args.iter().any(|a| a == "--load") {
        println!(
            "LOOK  drop a track onto player {} in the app (60 s)",
            player.number
        );
        let until = Instant::now() + Duration::from_secs(60);
        while player.heard.lock().unwrap().load.is_none() && Instant::now() < until {
            std::thread::sleep(QUIET);
        }
        match player.heard.lock().unwrap().load {
            Some(track) => checks.say(true, "load command", &format!("track {track}")),
            None => checks.say(false, "load command", "none came"),
        };
    }

    // 8. A set: what a deck would notice while the person uses the device.
    if let Some(seconds) = watch {
        let (drops, still_gone) = watch_set(player, ip, &song, Duration::from_secs(seconds));
        checks.say(
            !still_gone,
            "still connected at the end",
            &format!("{drops} interruption(s) in {seconds} s"),
        );
    }
}

struct Song {
    id: u32,
    title: String,
    artist: String,
    path: String,
    size: u64,
}

type Failure = Box<dyn std::error::Error>;
type Row = Vec<Argument>;

fn text(row: &Row, at: usize) -> String {
    match row.get(at) {
        Some(Argument::String(s)) => s.clone(),
        other => format!("{other:?}"),
    }
}

fn number_at(row: &Row, at: usize) -> u32 {
    match row.get(at) {
        Some(Argument::Number(n)) => *n,
        _ => 0,
    }
}

fn numbers(args: &[u32]) -> Vec<Argument> {
    args.iter().map(|&n| Argument::Number(n)).collect()
}

/// One menu: the header's count, then the rows up to `limit`.
fn menu(
    db: &mut Database,
    ctx: u32,
    request: u16,
    args: &[u32],
    limit: u32,
) -> Result<(u32, Vec<Row>), Failure> {
    let mut all = vec![ctx];
    all.extend_from_slice(args);
    let header = db.request(request, numbers(&all))?;
    let count = header.first().map_or(0, |m| number_at(&m.arguments, 1));
    let take = count.min(limit);
    let mut rows = Vec::new();
    let mut messages = db.request(kind::RENDER, numbers(&[ctx, 0, take, 0, count, 0xc, 1, 0]))?;
    loop {
        if messages.is_empty() {
            return Err("the connection closed in the middle of a menu".into());
        }
        for message in messages.drain(..) {
            if message.kind == kind::MENU_FOOTER {
                return Ok((count, rows));
            }
            if message.kind == kind::MENU_ITEM {
                rows.push(message.arguments);
            }
        }
        messages = db.receive()?;
    }
}

fn blob_len(db: &mut Database, request: u16, args: &[u32]) -> Result<usize, Failure> {
    let reply = db.request(request, numbers(args))?;
    Ok(match reply.first().and_then(|m| m.arguments.get(3)) {
        Some(Argument::Blob(b)) => b.len(),
        _ => 0,
    })
}

/// What was checked, and what came out.
type Lines = Vec<(&'static str, String)>;

fn browse(player: &Player, ip: Ipv4Addr) -> Result<(Song, Lines), Failure> {
    let ctx = (u32::from(player.number) << 24) | 0x01_0301;
    let mut lines = Vec::new();
    let host = IpAddr::V4(ip);
    let t = Instant::now();
    let port = database_port(SocketAddr::new(host, rbl_dbserver::PORT_QUERY))?;
    let mut db = Database::connect(SocketAddr::new(host, port), player.number)?;
    lines.push((
        "library opened",
        format!("port {port} in {:?}", t.elapsed()),
    ));
    let t = Instant::now();
    let (categories, _) = menu(&mut db, ctx, kind::ROOT_MENU, &[0, 0x5cf_ffff], 40)?;
    let (tracks, rows) = menu(&mut db, ctx, kind::TRACK_MENU, &[0], 8)?;
    let (playlists, _) = menu(&mut db, ctx, kind::PLAYLIST_MENU, &[0, 0, 1], 8)?;
    lines.push((
        "library browsed",
        format!(
            "{categories} categories, {tracks} tracks, {playlists} playlists at the top, in {:?}",
            t.elapsed()
        ),
    ));
    let row = rows.first().ok_or("the library is empty")?;
    let id = number_at(row, 1);
    let t = Instant::now();
    let (_, metadata) = menu(&mut db, ctx, kind::METADATA, &[id], 16)?;
    let (_, info) = menu(&mut db, ctx, kind::TRACK_INFO, &[id], 7)?;
    let path_row = info.get(4).ok_or("no path in the track info")?;
    let song = Song {
        id,
        title: text(metadata.first().ok_or("no title")?, 3),
        artist: metadata.get(1).map_or_else(String::new, |r| text(r, 3)),
        path: text(path_row, 3),
        size: u64::from(number_at(path_row, 0)),
    };
    let grid = blob_len(&mut db, kind::BEAT_GRID, &[ctx, id])?;
    let preview = blob_len(&mut db, kind::WAVEFORM_PREVIEW, &[ctx, 0, id, 0])?;
    lines.push((
        "track looked up",
        format!(
            "id {id} {:?}, beat grid {grid} bytes, waveform {preview} bytes, in {:?}",
            song.title,
            t.elapsed()
        ),
    ));
    Ok((song, lines))
}

fn read_song(ip: Ipv4Addr, path: &str) -> Result<Vec<u8>, Failure> {
    let (export, relative) = rbl_link::files::split(path).ok_or("the path names no share")?;
    let portmap = SocketAddr::new(IpAddr::V4(ip), rbl_nfs::REKORDBOX_PORTMAP_PORT);
    Ok(mount(portmap, &export)?.read_file(&relative)?)
}

fn audio_kind(bytes: &[u8]) -> Option<&'static str> {
    let at = |i: usize, want: &[u8]| bytes.get(i..i + want.len()) == Some(want);
    if at(0, b"ID3")
        || (bytes.first() == Some(&0xff) && bytes.get(1).is_some_and(|b| b & 0xe0 == 0xe0))
    {
        Some("MP3")
    } else if at(0, b"fLaC") {
        Some("FLAC")
    } else if at(0, b"RIFF") && at(8, b"WAVE") {
        Some("WAV")
    } else if at(0, b"FORM") && at(8, b"AIF") {
        Some("AIFF")
    } else if at(4, b"ftyp") {
        Some("M4A")
    } else {
        None
    }
}

/// FNV-1a: enough to compare the read with the file on the device.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
    })
}

// ---- a set ---------------------------------------------------------------

struct Line {
    what: &'static str,
    since: Option<Instant>,
    longest: Duration,
    drops: u32,
}

impl Line {
    fn new(what: &'static str) -> Self {
        Self {
            what,
            since: None,
            longest: Duration::ZERO,
            drops: 0,
        }
    }

    fn note(&mut self, from: Instant, ok: bool, why: &str) {
        let at = from.elapsed().as_secs_f32();
        match (ok, self.since) {
            (false, None) => {
                self.since = Some(Instant::now());
                self.drops += 1;
                println!("{at:7.1} s  {} STOPPED ({why})", self.what);
            }
            (true, Some(since)) => {
                let gone = since.elapsed();
                self.longest = self.longest.max(gone);
                self.since = None;
                println!(
                    "{at:7.1} s  {} back after {:.1} s",
                    self.what,
                    gone.as_secs_f32()
                );
            }
            _ => {}
        }
    }

    /// How often it stopped, and whether it is gone now.
    fn end(&mut self) -> (u32, bool) {
        if let Some(since) = self.since {
            self.longest = self.longest.max(since.elapsed());
        }
        println!(
            "SET   {}: {} interruption(s), longest {:.1} s{}",
            self.what,
            self.drops,
            self.longest.as_secs_f32(),
            if self.since.is_some() {
                ", STILL GONE"
            } else {
                ""
            }
        );
        (self.drops, self.since.is_some())
    }
}

fn watch_set(player: &Player, ip: Ipv4Addr, song: &Song, length: Duration) -> (u32, bool) {
    println!(
        "watching for {} s: use the app, switch apps, lock the screen",
        length.as_secs()
    );
    let from = Instant::now();
    std::thread::scope(|scope| {
        let announcements = scope.spawn(|| {
            let mut line = Line::new("announcements");
            while from.elapsed() < length {
                let last = player.heard.lock().unwrap().keep_alives.last().copied();
                let quiet = last.map_or(length, |t| t.elapsed());
                line.note(
                    from,
                    quiet < Duration::from_secs(6),
                    "none for 6 s: a player may have dropped the source by now",
                );
                std::thread::sleep(QUIET);
            }
            line.end()
        });
        let library = scope.spawn(|| {
            let mut line = Line::new("library answers");
            let host = IpAddr::V4(ip);
            let ctx = (u32::from(player.number) << 24) | 0x01_0301;
            let mut open: Option<Database> = None;
            while from.elapsed() < length {
                let answer = (|| -> Result<(), Failure> {
                    if open.is_none() {
                        let port = database_port(SocketAddr::new(host, rbl_dbserver::PORT_QUERY))?;
                        open = Some(Database::connect(
                            SocketAddr::new(host, port),
                            player.number,
                        )?);
                    }
                    let db = open.as_mut().ok_or("closed")?;
                    let (rows, _) = menu(db, ctx, kind::METADATA, &[song.id], 16)?;
                    if rows == 0 {
                        Err("an empty answer".into())
                    } else {
                        Ok(())
                    }
                })();
                if let Err(e) = &answer {
                    open = None;
                    line.note(from, false, &e.to_string());
                } else {
                    line.note(from, true, "");
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            line.end()
        });
        let songs = scope.spawn(|| {
            let mut line = Line::new("song reads");
            let mut slowest = Duration::ZERO;
            let mut reads = 0_u32;
            let mut open: Option<(RpcClient, [u8; rbl_nfs::HANDLE_LEN])> = None;
            let mut offset = 0_u32;
            while from.elapsed() < length {
                let t = Instant::now();
                let answer = (|| -> Result<(), Failure> {
                    if open.is_none() {
                        let (export, relative) =
                            rbl_link::files::split(&song.path).ok_or("the path names no share")?;
                        let portmap =
                            SocketAddr::new(IpAddr::V4(ip), rbl_nfs::REKORDBOX_PORTMAP_PORT);
                        let handle = mount(portmap, &export)?.resolve(&relative)?;
                        open = Some((
                            RpcClient::connect(SocketAddr::new(IpAddr::V4(ip), rbl_nfs::NFS_PORT))?,
                            handle,
                        ));
                    }
                    let (client, handle) = open.as_mut().ok_or("closed")?;
                    let mut arguments = Writer::new();
                    arguments.opaque_fixed(handle).u32(offset).u32(8192).u32(0);
                    let results = client.call(
                        rbl_nfs::PROGRAM_NFS,
                        rbl_nfs::VERSION_NFS,
                        rbl_nfs::nfs_proc::READ,
                        &arguments.into_bytes(),
                    )?;
                    match Reader::new(&results).u32()? {
                        rbl_nfs::nfs_status::OK => Ok(()),
                        other => Err(format!("NFS status {other}").into()),
                    }
                })();
                match &answer {
                    Ok(()) => {
                        reads += 1;
                        slowest = slowest.max(t.elapsed());
                        line.note(from, true, "");
                    }
                    Err(e) => {
                        open = None;
                        line.note(from, false, &e.to_string());
                    }
                }
                offset = if u64::from(offset) + 16_384 < song.size {
                    offset + 8192
                } else {
                    0
                };
                std::thread::sleep(Duration::from_millis(40));
            }
            println!(
                "SET   {reads} reads of 8 KB, slowest {:.0} ms",
                slowest.as_secs_f32() * 1000.0
            );
            line.end()
        });
        [announcements, library, songs]
            .into_iter()
            .map(|t| t.join().unwrap_or((0, true)))
            .fold((0, false), |(drops, gone), (d, g)| (drops + d, gone || g))
    })
}

// ---- the player's own packets --------------------------------------------

fn header(kind: u8, player: &Player, length: u16) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.push(kind);
    let mut name = [0_u8; rbl_prolink::NAME_LEN];
    name[..NAME.len()].copy_from_slice(NAME.as_bytes());
    out.extend_from_slice(&name);
    out.extend_from_slice(&[0x01, 0x00, player.number]);
    out.extend_from_slice(&length.to_be_bytes());
    out
}

/// `kind 05`: what do you have in this slot?
fn media_query(player: &Player, asked: u8) -> Vec<u8> {
    let mut out = header(0x05, player, 12);
    out.extend_from_slice(&player.interface.address.octets());
    out.extend_from_slice(&u32::from(asked).to_be_bytes());
    out.extend_from_slice(&u32::from(rbl_prolink::SLOT_REKORDBOX).to_be_bytes());
    out
}

/// `kind 1a`: the answer to a load command, as a CDJ-3000 gives it.
fn load_answer(player: &Player) -> Vec<u8> {
    let mut out = header(rbl_prolink::LOAD_TRACK_ACK_KIND, player, 4);
    out.extend_from_slice(&[player.number, 1, 0, 0]);
    out
}

/// A CDJ-3000's status, from a capture: empty, or playing a song of theirs.
fn status_packet(player: &Player, app: u8) -> Vec<u8> {
    let track = player.playing.load(Ordering::Relaxed);
    let mut out = if track == 0 {
        STATUS_EMPTY.to_vec()
    } else {
        STATUS_PLAYING.to_vec()
    };
    out[0x21] = player.number;
    out[0x24] = player.number;
    if track != 0 {
        out[0x28] = app;
        out[0x2c..0x30].copy_from_slice(&track.to_be_bytes());
    }
    out
}

fn speak(player: &Player, announce: &UdpSocket, status: &UdpSocket) {
    let interface = &player.interface;
    let mac = if interface.mac == [0; 6] {
        [0x02, 0, 0, 0, 0, player.number]
    } else {
        interface.mac
    };
    let mut announced: Option<Instant> = None;
    while !player.stop.load(Ordering::Relaxed) {
        let app = player.heard.lock().unwrap().app.clone();
        if announced.is_none_or(|t| {
            t.elapsed() >= Duration::from_millis(rbl_prolink::KEEP_ALIVE_INTERVAL_MS)
        }) {
            announced = Some(Instant::now());
            let packet = KeepAlive {
                name: NAME.to_owned(),
                device_number: player.number,
                device_type: DeviceType::Cdj,
                mac,
                ip: interface.address,
                peers: u8::from(app.is_some()) + 1,
                generation: 3,
            }
            .encode();
            if let Err(e) =
                announce.send_to(&packet, (interface.broadcast(), rbl_prolink::PORT_ANNOUNCE))
            {
                println!("announcing failed: {e}");
            }
        }
        if let Some((ip, number, _)) = app {
            let _ = status.send_to(
                &status_packet(player, number),
                (ip, rbl_prolink::PORT_STATUS),
            );
        }
        std::thread::sleep(QUIET);
    }
}

fn hear_announcements(player: &Player, socket: &UdpSocket) {
    listen(
        player,
        socket,
        rbl_prolink::PORT_ANNOUNCE,
        |packet, from, heard| {
            if let Ok(alive) = KeepAlive::decode(packet) {
                if alive.device_type == DeviceType::Rekordbox {
                    heard.keep_alives.push(Instant::now());
                    heard.app = Some((from, alive.device_number, alive.name));
                }
            }
            None
        },
    );
}

fn hear_status(player: &Player, socket: &UdpSocket) {
    let word = |packet: &[u8], at: usize| {
        packet
            .get(at..at + 4)
            .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    listen(
        player,
        socket,
        rbl_prolink::PORT_STATUS,
        |packet, _, heard| {
            match rbl_prolink::packet_kind(packet) {
                Ok(0x29) => heard.statuses.push(Instant::now()),
                Ok(0x06) => heard.media = Some((word(packet, 0xa4), word(packet, 0xac))),
                Ok(rbl_prolink::LOAD_TRACK_KIND) => {
                    heard.load = Some(word(packet, 0x2c));
                    return Some(load_answer(player));
                }
                _ => {}
            }
            None
        },
    );
}

fn listen(
    player: &Player,
    socket: &UdpSocket,
    port: u16,
    mut on: impl FnMut(&[u8], Ipv4Addr, &mut Heard) -> Option<Vec<u8>>,
) {
    let mut buffer = [0_u8; 2048];
    while !player.stop.load(Ordering::Relaxed) {
        let Ok((len, SocketAddr::V4(from))) = socket.recv_from(&mut buffer) else {
            continue;
        };
        if *from.ip() == player.interface.address {
            continue;
        }
        let packet = &buffer[..len];
        let Ok(kind) = rbl_prolink::packet_kind(packet) else {
            continue;
        };
        let answer = {
            let mut heard = player.heard.lock().unwrap();
            *heard.kinds.entry((port, kind)).or_default() += 1;
            on(packet, *from.ip(), &mut heard)
        };
        if let Some(answer) = answer {
            let _ = socket.send_to(&answer, SocketAddrV4::new(*from.ip(), port));
        }
    }
}

fn spawn(
    player: &Arc<Player>,
    socket: &Arc<UdpSocket>,
    work: fn(&Player, &UdpSocket),
) -> std::thread::JoinHandle<()> {
    let (player, socket) = (Arc::clone(player), Arc::clone(socket));
    std::thread::spawn(move || work(&player, &socket))
}

/// A LINK port on the chosen interface, shared like a player's.
fn open(interface: &Interface, port: u16) -> UdpSocket {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).unwrap();
    socket.set_reuse_address(true).unwrap();
    #[cfg(unix)]
    socket.set_reuse_port(true).unwrap();
    socket.set_broadcast(true).unwrap();
    socket.set_read_timeout(Some(QUIET)).unwrap();
    pin(&socket, &interface.name);
    socket
        .bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())
        .unwrap_or_else(|e| {
            panic!("port {port}: {e} (is rekordbox or rbxport running on this computer?)")
        });
    socket.into()
}

#[cfg(target_vendor = "apple")]
fn pin(socket: &socket2::Socket, name: &str) {
    let index = if_addrs::get_if_addrs()
        .ok()
        .and_then(|all| all.into_iter().find(|i| i.name == name))
        .and_then(|i| i.index)
        .and_then(std::num::NonZeroU32::new);
    socket.bind_device_by_index_v4(index).unwrap();
}

#[cfg(target_os = "linux")]
fn pin(socket: &socket2::Socket, name: &str) {
    socket.bind_device(Some(name.as_bytes())).unwrap();
}

#[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
fn pin(_socket: &socket2::Socket, _name: &str) {}
