#!/usr/bin/env python3
"""What an upstream update means for the iPad version.

    python3 scripts/ipad-update-report.py v1.14.1 v1.15.0

A merge can be clean and still switch something off on an iPad, so this prints what no compiler or
merge conflict reports. It only reads the repository, and never runs upstream's code.

1. Names the iPad layer relies on that are gone. The exit code is 1 if there are any, and 2 if the
   report itself could not be made.
2. New rules that apply to a Mac and skip an iPad.
3. New windows and commands.
"""
import re
import subprocess
import sys

CLIENT, TYPES = "src/ipc/client.ts", "src/ipc/types.ts"
TABLE, PREFS = "src/views/browser/TrackTable.tsx", "src/lib/preferences.ts"
PLAYER, TREE = "src/views/player/Player.module.css", "src/views/tree/TreeView.module.css"
SYNC = "src/views/sync/SyncManager"
SHELL = "src-tauri/src/lib.rs"

# What it is, where upstream keeps it, how to recognise it, and the names.
RELIED_ON = [
    ("client function", CLIENT, r"export (async )?function {}\b", "nativeTrackDragging setHistoryMenu getBackend"),
    ("shortcut function", "src/lib/shortcuts.ts", r"export function {}\b", "menuAccelerator"),
    ("backend method", TYPES, r"^  {}\(", "openPreferences openSyncWindow openReportWindow openLogWindow"
     " openMissingFiles closeWindow onMenu setMenuLabels setMenuEnabled checkForUpdate appVersion tell switchLibrary"
     " exportLoopWav exportPlaylistFile exportXml saveLogText"),
    ("menu command", "src-tauri/src/menu.rs", r'"{}"', "import import-folder import-xml missing duplicates export-xml"
     " undo redo info sub layout-one layout-two layout-simple layout-browser settings locate-loaded"),
    ("setting", PREFS, r"\b{}\b", "browseFontSize browseLineSpace treeLineSpace protectLibrary doubleClickToEdit"
     " hideItunes rbl\\.preferences"),
    ("style", PLAYER, r"\.{}\b", "padDelete padCluster player"),
    ("style", TREE, r"\.{}\b", "ejectButton"),
    ("style", SYNC + ".module.css", r"\.{}\b", "column list empty formatButton"),
    ("style", "src/views/library/NewLibraryDialog.module.css", r"\.{}\b", "buttons"),
    ("style", "src/views/settings/Preferences.module.css", r"\.{}\b", "aboutHeader aboutUpdates"),
    ("style setting", "src", r"{}:", "--s-menu-row-h --s-player-right-w --s-pad-tab-w"),
    ("label", "src", r'data-testid="{}"', "player-overview player-detail track-scroll"),
    ("page structure", TABLE, r"{}", 'role="radio" aria-selected data-col role="separator"'),
    ("page structure", SYNC + ".tsx", r"{}", 'aria-label="Device" aria-label="Devices"'),
    ("page structure", "src/components", r"{}", 'role="menu"'),
    ("page structure", "index.html", r"{}", "/src/main\\.tsx"),
]
MAC_RUST = re.compile(r'target_os\s*=\s*"macos"')
MAC_PAGE = re.compile(r"\bdetectPlatform\(|\bisMac\b|\.mac\b")


def stop(message):
    print(message, file=sys.stderr)
    sys.exit(2)


def git(*args, ok=(0,)):
    done = subprocess.run(["git", *args], capture_output=True, text=True, encoding="utf-8", errors="replace")
    if done.returncode not in ok:
        stop(f"git {' '.join(args[:3])}: {done.stderr.strip()}")
    return done


def missing(version):
    for kind, path, pattern, names in RELIED_ON:
        for name in names.split():
            found = git("grep", "-qPe", pattern.replace("{}", name), version, "--", path, ok=(0, 1))
            if found.returncode:
                yield f"{kind}: {name.replace(chr(92), '')}  (was in {path})"


def added(old, new, paths, pattern):
    path, line = "", 0
    for text in git("diff", "--unified=0", "--no-color", old, new, "--", *paths).stdout.splitlines():
        if text.startswith("+++ "):
            path = text[6:]
        elif text.startswith("@@"):
            line = int(re.search(r"\+(\d+)", text).group(1)) - 1
        elif text.startswith("+"):
            line += 1
            if pattern.search(text) and not re.search(r"\.(test|spec)\.", path):
                yield f"{path}:{line}  {text[1:].strip()[:110]}"


def commands(version):
    handler = re.search(r"generate_handler!\[(.*?)\n\s*\]", git("show", f"{version}:{SHELL}").stdout, re.S)
    if not handler:
        stop(f"{version}: the list of commands in {SHELL} has moved; update this script")
    return set(re.findall(r"^\s*([\w:]+),", handler.group(1), re.M))


def show(title, lines, why):
    lines = list(lines)
    print(f"\n## {title}: {len(lines)}\n")
    if lines:
        print(why + "\n")
        print("\n".join(f"- {line}" for line in lines))
    return lines


def main():
    if len(sys.argv) != 3:
        stop(__doc__)
    old, new = sys.argv[1:]
    count = git("rev-list", "--count", f"{old}..{new}").stdout.strip()
    print(f"# iPad check: {old} to {new} ({count} upstream commits)")
    gone = show("Names that are gone", missing(new), "The iPad layer uses these. Find what replaced them before merging.")
    show("New Mac-only rules in the engine", added(old, new, ["*.rs", ":!vendor"], MAC_RUST),
         "Decide for each line: should the iPad do this too?")
    vendored = git("diff", "--name-only", old, new, "--", "vendor").stdout.splitlines()
    show("Changed copies of other projects", sorted({"/".join(path.split("/")[:2]) for path in vendored}),
         "Upstream keeps its own copy of these. Does the iPad build still use the parts it needs?")
    show("New Mac checks in the interface", added(old, new, ["src/*.ts", "src/*.tsx"], MAC_PAGE),
         "The page takes an iPad for a Mac. Decide whether that is right for each line.")
    show("New windows", added(old, new, ["src-tauri/src/*.rs"], re.compile(r"WebviewWindowBuilder::new\(")),
         "An iPad has one window. Each of these needs a version drawn in the page.")
    show("New commands", sorted(commands(new) - commands(old)), "Check that each one makes sense on an iPad.")
    return 1 if gone else 0


if __name__ == "__main__":
    sys.exit(main())
