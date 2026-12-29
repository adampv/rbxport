# Rules for the iPad version

The goal is an iPad app that takes in every upstream release with little work. These rules serve that goal.

## Writing iPad code

1. **New files first.** iPad code lives in its own files: `src/ipad/`, `src-tauri/src/mobile/`, and new files next to
   the engine code they belong to.
2. **No edits to upstream's interface.** `vite.ipad.config.ts` swaps whole modules for the iPad build, and
   `src/ipad/ipad.css` restyles upstream's components by their class names.
3. **Small hooks in the engine**, only where there is no other way. Put a hook in a spot that upstream rarely edits. Two
   hooks conflicted in a trial merge until they were moved.
4. **No tidying of upstream code.** No renames, no reformatting.
5. **General bugs belong upstream.** Its `CONTRIBUTING.md` says how to offer a fix. A fix that is needed here first can
   be taken early, see [updating.md](updating.md).

## The real risk is silence

iPadOS is `target_os = "ios"`. A rule that upstream writes for `target_os = "macos"` merges without a conflict,
compiles, and then does nothing on an iPad. It has happened: v1.12.0 and v1.14.0 added FAT32 protection for macOS only.

So after every merge, read the output of `scripts/ipad-update-report.py`. It lists new macOS-only rules, new windows and
new commands. It also fails when one of the names the iPad layer relies on has gone.

Rust's `target_vendor = "apple"` covers macOS and iPadOS together. Prefer it in new code that both need.

## Checking a change

```sh
pnpm exec tsc --noEmit
pnpm exec eslint src/ipad --max-warnings 0
pnpm exec vitest run src/ipad
pnpm exec vite build --config vite.ipad.config.ts
cargo test --workspace
```

The desktop app has to keep working, too. It does not contain `src/ipad/`, `src-tauri/src/mobile/` and
`crates/rbl-devices/src/ipad.rs`, but its build checks the types in `src/ipad/`. The changes in the engine, such as
`half_done.rs`, are in it: test them there as well.

After a push to `ipad` or to a branch called `draft/...`, GitHub checks the types and builds the page, on Linux. Its
Macs work only for a pull request into `ipad`, such as the one for an upstream release, and when somebody starts them
with "Run workflow" on the Actions page, which GitHub shows once `ipad` is the default branch. A Mac then builds the app
and starts it in a simulated iPad. The run keeps a screenshot, and a small copy of it stands in the log. If the pull
request changes what writes a stick, another Mac pulls a FAT32 stick image out during real saves (`ipad-stick.yml`).

Keep it that rare. GitHub has stopped the jobs of this fork once, see
[building.md](building.md#when-github-does-not-run-the-jobs).

## More

- [building.md](building.md): build the app, put it on a real iPad and test that iPad
- [stick-safety.md](stick-safety.md): what keeps a USB stick whole, how that is tested, what is still open. Read it
  before you change anything that writes a stick
- [link-test.md](link-test.md): try PRO DJ LINK without a player
- [updating.md](updating.md): take in a new upstream release
