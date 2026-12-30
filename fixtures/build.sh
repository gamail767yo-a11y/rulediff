#!/bin/sh
# Build two local Git snapshots containing obviously synthetic public rule text.
set -eu
if [ "$#" -ne 1 ]; then
  echo 'Usage: sh fixtures/build.sh NEW_DIRECTORY' >&2
  exit 2
fi
case "$1" in /*) path="$1" ;; *) path="$(pwd -P)/$1" ;; esac
case "$path" in */. | */.. | */) echo 'Choose an unused directory name.' >&2; exit 2 ;; esac
umask 077
mkdir "$path"
root=$(cd "$path" && pwd -P)
mkdir "$root/empty-template" "$root/synthetic-home"
repo="$root/repo"
rg() {
  env -i PATH="$PATH" HOME="$root/synthetic-home" LC_ALL=C TZ=UTC GIT_CONFIG_NOSYSTEM=1 \
    GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME='Synthetic Fixture' GIT_AUTHOR_EMAIL='fixture@example.invalid' \
    GIT_COMMITTER_NAME='Synthetic Fixture' GIT_COMMITTER_EMAIL='fixture@example.invalid' \
    GIT_AUTHOR_DATE='2001-01-01T00:00:00Z' GIT_COMMITTER_DATE='2001-01-01T00:00:00Z' \
    git -c gc.auto=0 -c core.autocrlf=false -c core.hooksPath="$root/empty-template" -C "$root" "$@"
}
rg init -q -b baseline --object-format=sha1 --template="$root/empty-template" "$repo"
mkdir -p "$repo/services/editor/src/component" "$repo/services/viewer" "$repo/services/switch" \
  "$repo/services/absent" "$repo/services/remove" "$repo/services/unicode" "$repo/services/whitespace/deep" \
  "$repo/services/large/deep" "$repo/services/link" "$repo/services/tree/AGENTS.override.md" "$repo/services/canary"

printf 'RED!\n' > "$repo/AGENTS.md"
printf 'base-note\n' > "$repo/services/AGENTS.md"
printf 'shaded\n' > "$repo/services/AGENTS.override.md"
printf 'first\nBASE-FIX\n' > "$repo/services/editor/AGENTS.md"
: > "$repo/services/editor/src/AGENTS.override.md"
printf 'masked-standard-one\n' > "$repo/services/editor/src/AGENTS.md"
printf 'laters\n' > "$repo/services/editor/src/component/AGENTS.md"
printf 'sibling-not-on-path-a\n' > "$repo/services/viewer/AGENTS.md"
printf 'same-visible-bytes\n' > "$repo/services/switch/AGENTS.md"
printf 'synthetic marker\n' > "$repo/services/absent/README.md"
printf 'synthetic marker\n' > "$repo/services/remove/README.md"
printf 'removable\n' > "$repo/services/remove/AGENTS.md"
printf '👩X\n' > "$repo/services/unicode/AGENTS.md"
printf '\t \nbody-later\n' > "$repo/services/whitespace/AGENTS.md"
printf 'OK!\n' > "$repo/services/whitespace/deep/AGENTS.md"
awk 'BEGIN { for (i=0; i<32780; i++) printf "Z" }' > "$repo/services/large/AGENTS.md"
printf 'later than big\n' > "$repo/services/large/deep/AGENTS.md"
ln -s ../editor/AGENTS.md "$repo/services/link/AGENTS.override.md"
printf 'regular-next-to-symlink\n' > "$repo/services/link/AGENTS.md"
printf 'directory marker only\n' > "$repo/services/tree/AGENTS.override.md/README.md"
printf 'regular-next-to-tree\n' > "$repo/services/tree/AGENTS.md"
printf 'SYNTHETIC_RULEDIFF_TEXT_CANARY\n' > "$repo/services/canary/AGENTS.md"
mkdir -p "$repo/services/custom/deep" "$repo/services/custom/blank" "$repo/services/custom/linked"
printf 'TEAM1234\n' > "$repo/services/custom/TEAM_GUIDE.md"
printf 'STYLE1\n' > "$repo/services/custom/STYLE.md"
printf 'CANONICAL\n' > "$repo/services/custom/deep/AGENTS.md"
printf 'MASKED\n' > "$repo/services/custom/deep/TEAM_GUIDE.md"
: > "$repo/services/custom/blank/TEAM_GUIDE.md"
printf 'MASKED-BY-BLANK\n' > "$repo/services/custom/blank/STYLE.md"
ln -s ../TEAM_GUIDE.md "$repo/services/custom/linked/TEAM_GUIDE.md"
printf 'MASKED-BY-LINK\n' > "$repo/services/custom/linked/STYLE.md"
rg -C "$repo" add --all
rg -C "$repo" commit -q -m 'Baseline public rule fixture'

rg -C "$repo" checkout -q -b candidate
printf 'CYAN\n' > "$repo/AGENTS.md"
printf 'base-edit\n' > "$repo/services/AGENTS.md"
printf 'first\nCAND-FIX\n' > "$repo/services/editor/AGENTS.md"
printf ' \t\n' > "$repo/services/editor/src/AGENTS.override.md"
printf 'masked-standard-two\n' > "$repo/services/editor/src/AGENTS.md"
printf 'sibling-not-on-path-b\n' > "$repo/services/viewer/AGENTS.md"
mv "$repo/services/switch/AGENTS.md" "$repo/services/switch/AGENTS.override.md"
: > "$repo/services/absent/AGENTS.md"
rm "$repo/services/remove/AGENTS.md"
printf '👩Y\n' > "$repo/services/unicode/AGENTS.md"
printf '\t \nbody-edited\n' > "$repo/services/whitespace/AGENTS.md"
rm "$repo/services/link/AGENTS.override.md"
printf 'regular-override-replaces-same-fixture-symlink\n' > "$repo/services/link/AGENTS.override.md"
printf 'SYNTHETIC_RULEDIFF_NEW_TEXT_CANARY\n' > "$repo/services/canary/AGENTS.md"
printf 'TEAM5678\n' > "$repo/services/custom/TEAM_GUIDE.md"
printf 'ALTERED BUT MASKED\n' > "$repo/services/custom/deep/TEAM_GUIDE.md"
rg -C "$repo" add --all
rg -C "$repo" commit -q -m 'Candidate public rule fixture'
printf '%s\n' "$repo"
