//! `stickcheck`: reads a stick, or a folder of songs, and prints one answer.
#![allow(clippy::print_stdout, clippy::print_stderr, reason = "the report of a command-line program")]

use rbl_stickcheck::{check_songs, check_stick, Level, Options, Problem, Progress, Report, Verdict};
use std::{collections::BTreeSet, io::{IsTerminal, Write}, path::PathBuf, process::ExitCode, time::Instant};

const HELP: &str = "\
Checks music for DJ players. It only reads and never changes a file.

  stickcheck stick <folder of the stick>   is everything on this stick going to play?
  stickcheck songs <folder>                which songs here are broken, before any export?

  --originals    also compare each song on the stick with the original it was copied from
  --used         the stick was in a player since the export, so its library may have changed
  --quick        do not decode the songs; compares headers, lengths and checksums only
  --all          list every note and warning, not only the first ones of a kind
  --json         print the whole report as JSON

A stick is only proven after it was unplugged and plugged in again: before that the
computer may answer from its memory. Ends with 0 when nothing is broken, also with
warnings, 1 when something will not play and 2 when the check could not run.";

/// Warnings and notes of one kind shown without `--all`.
const SHOWN: usize = 5;

#[allow(clippy::struct_excessive_bools, reason = "one for each switch")]
struct Asked { stick: bool, folder: PathBuf, originals: bool, used: bool, quick: bool, all: bool, json: bool }

fn asked() -> Option<Asked> {
    let mut asked = Asked { stick: true, folder: PathBuf::new(), originals: false, used: false, quick: false, all: false, json: false };
    let mut plain = Vec::new();
    for argument in std::env::args_os().skip(1) {
        match argument.to_str() {
            Some("--originals") => asked.originals = true,
            Some("--used") => asked.used = true,
            Some("--quick") => asked.quick = true,
            Some("--all") => asked.all = true,
            Some("--json") => asked.json = true,
            Some(other) if other.starts_with("--") => return None,
            _ => plain.push(argument),
        }
    }
    let [command, folder] = <[_; 2]>::try_from(plain).ok()?;
    asked.stick = match command.to_str()? { "stick" => true, "songs" => false, _ => return None };
    asked.folder = PathBuf::from(folder);
    Some(asked)
}

fn main() -> ExitCode {
    let Some(asked) = asked() else {
        eprintln!("{HELP}");
        return ExitCode::from(2);
    };
    if !asked.folder.is_dir() {
        eprintln!("There is no folder {}.", asked.folder.display());
        return ExitCode::from(2);
    }
    let find = |source: &str| Some(PathBuf::from(source));
    let options = Options { decode: !asked.quick, used_since_export: asked.used, find_source: if asked.originals { Some(&find) } else { None }, ..Options::default() };
    let (live, started) = (std::io::stderr().is_terminal(), Instant::now());
    let mut last = Instant::now();
    let mut progress = |now: &Progress| {
        if live && (last.elapsed().as_millis() > 200 || now.done == now.total) {
            last = Instant::now();
            let left = started.elapsed().as_secs().saturating_mul(now.bytes_total.saturating_sub(now.bytes_done)) / now.bytes_done.max(1);
            eprint!("\r{} of {} songs, about {} left      ", now.done, now.total, time(left));
            let _ = std::io::stderr().flush();
        }
        true
    };
    let report = if asked.stick { check_stick(&asked.folder, &options, &mut progress) } else { check_songs(&asked.folder, &options, &mut progress) };
    if live {
        eprint!("\r{:60}\r", "");
    }
    if asked.json {
        match serde_json::to_string_pretty(&serde_json::json!({ "verdict": report.verdict(), "report": report })) {
            Ok(text) => println!("{text}"),
            Err(error) => eprintln!("{error}"),
        }
    } else {
        print(&asked, &report);
    }
    if report.verdict() == Verdict::NotReady || report.verdict() == Verdict::Unfinished { ExitCode::from(1) } else { ExitCode::SUCCESS }
}

/// What to do about a stick that is not ready, unless the problem itself says so.
fn what_now(report: &Report) -> &'static str {
    const STOPPED: [&str; 2] = ["unfinished-export", "stopped-export"];
    const LOST: [&str; 12] = [
        "missing-song", "changed-song", "wrong-size", "missing-analysis", "changed-analysis", "damaged-analysis", "wrong-analysis",
        "missing-library", "damaged-library", "unreadable-library", "unreadable-name", "unreadable",
    ];
    let any = |codes: &[&str]| report.problems.iter().any(|problem| problem.level == Level::Error && codes.contains(&problem.code));
    if any(&STOPPED) {
        ""
    } else if any(&LOST) {
        "\nThe stick does not hold what the export wrote. Another save does not repair that, because it trusts sizes and dates.\n\
         Erase the stick or take another one, save to it, and check it again."
    } else if report.songs_as_exported == report.songs {
        "\nThe songs are as they were copied, so what is wrong with one is wrong on the computer, too. Replace it there and save again."
    } else {
        ""
    }
}

fn time(seconds: u64) -> String {
    match seconds {
        0..=99 => format!("{seconds} s"),
        100..=5999 => format!("{} min", seconds.div_ceil(60)),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    }
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "rounded for reading")]
fn print(asked: &Asked, report: &Report) {
    println!("{}", report.folder);
    let formats: Vec<_> = report.formats.iter().map(|(kind, count)| format!("{count} {kind}")).collect();
    println!(
        "{} songs ({}), {} of music, {:.1} GB read in {} ({:.0} MB/s from the drive)",
        report.songs, formats.join(", "), time(report.music_seconds), report.bytes as f64 / 1e9, time(report.seconds as u64),
        report.bytes as f64 / 1e6 / report.read_seconds.max(0.001),
    );
    if asked.stick {
        if let Some(exported) = &report.exported {
            println!("Exported {}", exported.get(..16).unwrap_or(exported));
        }
        println!("{} playlists with {} entries. {} songs are exactly what the export copied, {} were decoded to the end.", report.playlists, report.playlist_entries, report.songs_as_exported, report.songs_decoded);
        if asked.originals {
            println!("{} songs are the same as their originals.", report.songs_like_original);
        }
    }
    let files = |level| report.problems.iter().filter(|problem| problem.level == level).map(|problem| &problem.file).collect::<BTreeSet<_>>().len();
    let count = |level| report.problems.iter().filter(|problem| problem.level == level).count();
    println!();
    match report.verdict() {
        Verdict::Ready if asked.stick => println!("READY. Every song is on the stick, whole, and in both libraries."),
        Verdict::Ready => println!("ALL GOOD. Every song is whole."),
        Verdict::ReadyWithWarnings if asked.stick => println!("READY, with {} warnings.", count(Level::Warning)),
        Verdict::ReadyWithWarnings => println!("NO BROKEN SONGS, but {} warnings.", count(Level::Warning)),
        Verdict::NotReady if asked.stick => println!("NOT READY. Something is wrong with {} files.{}", files(Level::Error), what_now(report)),
        Verdict::NotReady => println!("{} BROKEN SONGS.", files(Level::Error)),
        Verdict::Unfinished => println!("NOT FINISHED. The check was stopped."),
    }
    for (level, heading) in [(Level::Error, "Fix this first"), (Level::Warning, "Warnings"), (Level::Note, "Good to know")] {
        let mut left: Vec<&Problem> = report.problems.iter().filter(|problem| problem.level == level).collect();
        if left.is_empty() {
            continue;
        }
        println!("\n{heading}:");
        while let Some(first) = left.first().copied() {
            let (kind, others): (Vec<_>, Vec<_>) = left.into_iter().partition(|problem| problem.code == first.code);
            left = others;
            let shown = if asked.all || level == Level::Error { kind.len() } else { SHOWN };
            for problem in kind.iter().take(shown) {
                if problem.file.is_empty() { println!("  {}", problem.text) } else { println!("  {}\n      {}", problem.file, problem.text) }
            }
            if kind.len() > shown {
                println!("  ... and {} more like this (--all lists them)", kind.len() - shown);
            }
        }
    }
}
