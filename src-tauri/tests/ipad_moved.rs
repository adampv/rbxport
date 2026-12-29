//! After an update of the app its folder has another path, and what the engine noted has to lead there.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../src/mobile/moved.rs"]
mod moved;

use moved::follow;
use std::fs::{create_dir_all, read_to_string, write};
use std::path::Path;

const OLD: &str = "/var/mobile/Containers/Data/Application/AAAA";
const NEW: &str = "/var/mobile/Containers/Data/Application/BBBB";

#[test]
fn full_paths_follow_the_app() {
    let place = tempfile::tempdir().unwrap();
    let (state, settings) = (place.path().join("rbxport/backups"), place.path().join("rekordbox3.settings"));
    // The very first start. There is nothing to change, not even the folder.
    follow(Path::new(OLD), &state, &[settings.clone()]).unwrap();

    let edit = state.join("analysis-journal/1/manifest.json");
    create_dir_all(edit.parent().unwrap()).unwrap();
    let texts = [
        // rbxport asks the system for the full path of this one, which has a longer beginning.
        (state.join("backup-destination.json"), format!("\"/private{OLD}/Documents/Backups\"")),
        (state.join("path-mappings.json"), format!("{{\"version\":1,\"rules\":[{{\"source\":\"/Users/me/Music\",\"target\":\"{OLD}/Documents/Müsic\"}}]}}")),
        (settings.clone(), format!("<VALUE name=\"masterDbDirectory\" val=\"{OLD}/Library/Pioneer/rekordbox/\"/>")),
        (edit.clone(), format!("{{\"path\":\"{OLD}/Library/Pioneer/rekordbox/share/x.DAT\"}}")),
        // Of another app, and of a stick.
        (state.join("other.json"), format!("\"{OLD}A/Documents\"")),
        (state.join("stick.json"), "\"/private/var/mobile/Library/LiveFiles/com.apple.filesystems.userfsd/1111\"".into()),
    ];
    for (file, text) in &texts { write(file, text).unwrap(); }
    let song = state.join("song.before");
    write(&song, [0xff, 0xfe, 0]).unwrap();

    let expect = |home: &str| for (file, text) in &texts {
        assert_eq!(read_to_string(file).unwrap(), text.replace(&format!("{OLD}/"), &format!("{home}/")), "{}", file.display());
    };
    follow(Path::new(OLD), &state, &[settings.clone()]).unwrap();
    expect(OLD);
    follow(Path::new(NEW), &state, &[settings.clone()]).unwrap();
    expect(NEW);
    follow(Path::new(NEW), &state, &[settings.clone()]).unwrap();
    expect(NEW);
    assert_eq!(std::fs::read(&song).unwrap(), [0xff, 0xfe, 0]);

    // A start that was cut off in the middle goes on from there.
    write(state.join("app-folder.txt"), format!("{OLD}/")).unwrap();
    write(&edit, &texts[3].1).unwrap();
    follow(Path::new(NEW), &state, &[settings]).unwrap();
    expect(NEW);
}
