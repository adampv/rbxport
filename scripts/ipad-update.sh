#!/usr/bin/env bash
# Brings a new upstream release to the iPad version, as a pull request.
#
#   scripts/ipad-update.sh            the newest upstream release
#   scripts/ipad-update.sh v1.15.0    this release
#
# It works on a new branch sync/<release> in a folder of its own. It never changes ipad, never forces a
# push and never runs anything that came with the release. docs/ipad/updating.md explains the steps.
#
# GH_TOKEN      may push branches, workflow files included, and open pull requests.
#               Without it the script only tries the merge and says what it found.
# UPSTREAM_URL  where the releases come from.
# OUT           folder for summary.md and report.md (default: a new temporary folder).
#
# Exit code: 0 nothing to do, or the pull request is open. 1 something failed. 2 the merge conflicts.
#            3 a release is waiting, but there is no token.
set -euo pipefail

UPSTREAM_URL=${UPSTREAM_URL:-https://github.com/chrisle/rbxport.git}
RELEASE='^v[0-9]+\.[0-9]+\.[0-9]+$' # leaves out nightly builds
tag=${1:-}

top=$(git rev-parse --show-toplevel)
cd "$top"
tmp=$(mktemp -d)
OUT=${OUT:-$tmp/out}
mkdir -p "$OUT"
work=$tmp/work
branch=''

cleanup() {
  cd "$top"
  git worktree remove --force "$work" 2>/dev/null || true
  # The branch stays only where the pull request needs it: on the server.
  if [ -n "$branch" ]; then git branch -q -D "$branch" 2>/dev/null || true; fi
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ] && [ -f "$OUT/summary.md" ]; then cat "$OUT/summary.md" >> "$GITHUB_STEP_SUMMARY"; fi
  case $OUT in "$tmp"/*) ;; *) rm -rf "$tmp" ;; esac
}
trap cleanup EXIT

say() { printf '%s\n' "$@" | tee -a "$OUT/summary.md"; }
stop() { local code=$1; shift; say "$@"; exit "$code"; }

# --- Is there anything new? -----------------------------------------------------------------------------

if [ -n "$tag" ] && ! [[ $tag =~ $RELEASE ]]; then stop 1 "'$tag' is not a release name such as v1.15.0."; fi

git ls-remote --refs --tags "$UPSTREAM_URL" | sed 's#.*refs/tags/##' | grep -E "$RELEASE" | sort -V > "$tmp/releases" ||
  stop 1 "Could not read upstream's releases from $UPSTREAM_URL."
tag=${tag:-$(tail -n 1 "$tmp/releases")}
grep -qx -- "$tag" "$tmp/releases" || stop 1 "Upstream has no release $tag."

git fetch -q origin +ipad:refs/remotes/origin/ipad
sed 's#.*#refs/tags/&:refs/tags/&#' "$tmp/releases" | xargs git fetch -q --no-tags --force "$UPSTREAM_URL"

if git merge-base --is-ancestor "$tag^{commit}" origin/ipad; then
  stop 0 "Nothing to do: the iPad version already contains $tag."
fi
if git ls-remote --exit-code --heads origin "refs/heads/sync/$tag" > /dev/null; then
  stop 0 "Nothing to do: the branch sync/$tag exists, so $tag is already being worked on. To start again, delete that branch."
fi
if git show-ref -q --verify "refs/heads/sync/$tag"; then stop 1 "You have a branch sync/$tag here. Rename or delete it first."; fi
old=$(git tag --merged origin/ipad | grep -E "$RELEASE" | sort -V | tail -n 1) ||
  stop 1 "The iPad version contains no upstream release, so there is nothing to compare $tag with."

# --- Early copies: upstream fixes that ipad took before their release ------------------------------------

if ! git config user.name > /dev/null; then
  export GIT_AUTHOR_NAME='github-actions[bot]' GIT_COMMITTER_NAME='github-actions[bot]'
  export GIT_AUTHOR_EMAIL='41898282+github-actions[bot]@users.noreply.github.com'
  export GIT_COMMITTER_EMAIL=$GIT_AUTHOR_EMAIL
fi
# The report script as it is on ipad, before anything from the release is in the folder.
git show origin/ipad:scripts/ipad-update-report.py > "$tmp/report.py"
git worktree add -q --no-track -b "sync/$tag" "$work" origin/ipad
branch=sync/$tag
cd "$work"

# Two commits make the same change when they add and remove the same lines. The lines around them (-U0
# leaves those out) may differ, because upstream moves a fix to newer code before it releases it.
git log --no-merges -p -U0 "$old..$tag" | git patch-id --stable > "$tmp/patches" # "<patch id> <commit>"
title() { git log --no-merges --format=%s "$@" 2> /dev/null | sed 's/ (#[0-9]*)$//'; } # without the pull request's number
title "$old..$tag" > "$tmp/titles"
GIT_INDEX_FILE=$tmp/index git read-tree "$tag"
has_lines_of() { git diff --binary "$1^" "$1" | GIT_INDEX_FILE=$tmp/index git apply --cached --check -R 2> /dev/null; }
git log --format=%B "$tag..origin/ipad" > "$tmp/messages"

taken_out='' unsure='' waiting=''
for copy in $(git log --no-merges --format=%H --grep='(cherry picked from commit [0-9a-f]\{40\})' "$tag..origin/ipad"); do
  grep -q "^This reverts commit $copy" "$tmp/messages" && continue
  from=$(git log -1 --format=%B "$copy" | sed -n 's/.*(cherry picked from commit \([0-9a-f]\{40\}\)).*/\1/p' | tail -n 1)
  line=$(git log -1 --format='%h %s' "$copy")
  same=$(git show -U0 "$copy" | git patch-id --stable | cut -d ' ' -f 1)
  # The title of the copy, and of the original where it is known.
  { title -1 "$copy"; title -1 "$from" || true; } > "$tmp/names"

  if git merge-base --is-ancestor "$from" "$tag" 2>/dev/null; then why="$tag contains the original, ${from:0:10}"
  elif twin=$(grep -m 1 "^$same " "$tmp/patches"); then twin=${twin#* }; why="$tag has the same change as ${twin:0:10}"
  elif has_lines_of "$copy"; then why="$tag already has these lines, as part of a larger commit"
  elif twin=$(grep -m 1 -Fxf "$tmp/names" "$tmp/titles"); then
    unsure+="- \`$line\`: $tag has a commit with the same title (\"$twin\"), but its change is not the same."$'\n'; continue
  else waiting+="- \`$line\`"$'\n'; continue
  fi

  if git revert --no-edit "$copy" > "$tmp/revert.log" 2>&1; then
    git commit -q --amend -m "$(git log -1 --format=%B)" -m "This was an early copy: $why."
    taken_out+="- \`$line\`: $why."$'\n'
  else
    git revert --abort
    unsure+="- \`$line\`: $why, but later iPad changes touch the same lines, so it could not be taken out."$'\n'
  fi
done
copies() {
  if [ -n "$taken_out" ]; then printf '\nEarly copies taken out before the merge:\n\n%s' "$taken_out"; fi
  if [ -n "$unsure" ]; then printf '\n**Please check.** Early copies left in, because it is not certain that %s replaces them:\n\n%s' "$tag" "$unsure"; fi
  if [ -n "$waiting" ]; then printf '\nEarly copies that %s does not seem to contain. They stay:\n\n%s' "$tag" "$waiting"; fi
}

# --- The merge ------------------------------------------------------------------------------------------

if ! git merge -q --no-ff --no-edit -m "Merge upstream $tag" "$tag" > "$tmp/merge.log" 2>&1; then
  git diff --name-only --diff-filter=U | sed 's/^/- /' > "$tmp/conflicts"
  git merge --abort 2> /dev/null || true
  [ -s "$tmp/conflicts" ] || stop 1 "Merging $tag failed: $(tail -n 5 "$tmp/merge.log")"
  stop 2 "# $tag does not merge by itself" "" "Nothing was pushed, and the iPad version is unchanged. These files need a person:" "" \
    "$(cat "$tmp/conflicts")" "$(copies)"
fi

# --- The report and the pull request --------------------------------------------------------------------

report=0
python3 -I "$tmp/report.py" "$old" "$tag" > "$OUT/report.md" 2>&1 || report=$?
{
  echo "Upstream's $tag, merged into the iPad version without a conflict ($(git rev-list --count "$old..$tag") commits since $old)."
  copies
  echo
  case $report in
    0) echo "The report below lists what a merge cannot see. Every line needs an answer: does the iPad need this too?" ;;
    1) echo "**Do not merge yet.** Names that the iPad version relies on are gone. The report below lists them first." ;;
    *) echo "**Do not merge yet.** The report could not be made. Its message is below." ;;
  esac
  printf '\n%s\n' '**When you merge, choose "Create a merge commit".** After a squash or a rebase the next update cannot tell what the iPad version already has.'
  # In a code block, so that names in upstream's code notify nobody. GitHub allows 65,536 characters.
  printf '\n~~~~~~~~text\n'
  head -c 55000 "$OUT/report.md"
  printf '\n~~~~~~~~\n'
  if [ "$(wc -c < "$OUT/report.md")" -gt 55000 ]; then echo "Cut short here. The job keeps the whole report."; fi
} > "$OUT/summary.md"
cat "$OUT/summary.md"

if [ -z "${GH_TOKEN:-}" ]; then
  stop 3 "" "**Nothing was pushed: the token is missing.** docs/ipad/updating.md says how to create it."
fi

repo=${GITHUB_REPOSITORY:-$(git remote get-url origin | sed -E 's#^.*github\.com[:/]##; s#\.git$##')}
push() { git -c credential.helper= -c credential.helper='!gh auth git-credential' push -q origin "$@"; }
push "refs/heads/$branch" ||
  stop 1 "" "**The branch could not be pushed.** The token needs Contents, Pull requests and Workflows, each with read and write, and may have run out."
if ! url=$(gh pr create --repo "$repo" --base ipad --head "$branch" --title "Update to $tag" --body-file "$OUT/summary.md"); then
  push --delete "refs/heads/$branch" || true # so that the next run starts again instead of finding a half-done branch
  stop 1 "" "**The pull request could not be opened,** so the branch was removed again. The token needs Pull requests with read and write."
fi
say "" "Opened $url"
