# Bringing over an upstream release

Upstream's `main` is one straight line with every release on it. Merging a release tag into `ipad` therefore only has to
deal with what changed since the last one. Never rebase `ipad`: that would replay every iPad change each time.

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

**Take it out again just before merging the release that contains it**, with `git revert <early copy>`. In a trial with
141 fixes from three past releases, 68 of them caused a conflict when they were left in, and none did when they were
taken out first.

List the early copies that are still in:

```sh
git log --grep="cherry picked from commit" --format="%h %s" v1.14.1..ipad
```

## The update job

`.github/workflows/ipad-update.yml` does steps 1 to 4 once a day, through `scripts/ipad-update.sh`. Only `main` stays as
it is, because the script takes the release straight from upstream. When upstream has a new release (nightly builds do
not count), it merges it on a branch `sync/<release>` and opens a pull request into `ipad` with the report as its text.
It never changes `ipad` itself. To start it by hand: Actions > iPad update > Run workflow, which GitHub shows once
`ipad` is the default branch. On your own computer, the script without a token tries everything and pushes nothing.

Do not use GitHub's **Sync fork** button on `ipad`. It merges upstream's `main` at once, without the report and the
tests.

| The job says | What to do |
| --- | --- |
| The files that conflict (red) | Do the routine above by hand. Once `sync/<release>` is pushed, the job leaves that release alone. |
| "The token is missing" (red) | Create it, see below. |
| "Please check", with an early copy | Compare it with upstream's version, then take it out or keep it. |

**Merge the pull request with "Create a merge commit".** After a squash or a rebase, git no longer knows that the
release is in `ipad`, and the next update conflicts with everything. In Settings > General, turn the other two off.

### Setting it up, once

1. Settings > General: make `ipad` the default branch. GitHub starts scheduled jobs from the default branch only.
2. Actions: turn workflows on (a fork starts with them off). Then open "iPad update" and see whether it is enabled:
   GitHub starts a fork with its scheduled jobs off. Upstream's own jobs "Sync support status" and "Label issue
   platform" stay off, because they need upstream's secrets.
3. Settings > Environments: create `ipad-update`. Under "Deployment branches and tags" choose selected branches and add
   `ipad`. Without that rule, a workflow file that arrives with a release could use the token.
4. Your account's Settings > Developer settings > Fine-grained tokens: create one for this repository only, with read
   and write for **Contents**, **Pull requests** and **Workflows**, and nothing else. Workflows is needed because
   releases change files in `.github/workflows`, and GitHub's built-in token may not push those.
5. Put it into the environment `ipad-update` as the secret `IPAD_UPDATE_TOKEN`.

The token runs out on the date you choose; the job then says that the branch could not be pushed. GitHub also stops
scheduled jobs after 60 days without a change in the repository, and says so by email.
