# Bringing over an upstream release

Upstream's `main` is one straight line with every release on it. Merging a release tag into `ipad` therefore
only has to deal with what changed since the last one. Never rebase `ipad`: that would replay every iPad
change each time.

Six past releases (v1.10.0 to v1.14.1, 1,118 commits) were merged this way in a trial, without a conflict.

## By hand

The example is a release called v1.15.0. `upstream` is https://github.com/chrisle/rbxport.git, fetch only.

1. Update the mirror and get the release.

   ```sh
   git fetch upstream --tags
   git push origin upstream/main:main
   git switch -c sync/v1.15.0 origin/ipad
   ```

2. Take out every fix that was brought over early and is part of this release (see below).

3. Merge.

   ```sh
   git merge v1.15.0
   ```

4. Read the report. Every line needs an answer: does the iPad need this too?

   ```sh
   python3 scripts/ipad-update-report.py v1.14.1 v1.15.0
   ```

5. Run the checks in [README.md](README.md), try the app in the simulator, then open a pull request into `ipad`.

If a merge conflicts, `ipad` stays as it is until the conflict is solved on the `sync/` branch.

## Taking one fix early

Sometimes a single upstream fix is needed before the release that contains it.

```sh
git cherry-pick -x <commit>
```

`-x` writes `(cherry picked from commit ...)` into the message, which marks it as an early copy.

**Take it out again just before merging the release that contains it**, with `git revert <early copy>`. In a
trial with 141 fixes from three past releases, 68 of them caused a conflict when they were left in, and none
did when they were taken out first.

List the early copies that are still in:

```sh
git log --grep="cherry picked from commit" --format="%h %s" v1.14.1..ipad
```
