#!/usr/bin/env bash
# Publishes a release for a v* tag from this run's artifacts (assets/), or, with
# --preflight, decides before any build whether the tag can still be published.
# Run from the repository root with TAG, GITHUB_REPOSITORY and GH_TOKEN set;
# --preflight also writes skip=1 to GITHUB_OUTPUT when there is nothing to build.
#
# A published release in this repository is immutable: GitHub takes no new file
# into it and replaces none. So a release is assembled as a draft, checked with
# scripts/release-check.mjs, and only then published and marked as the latest.
# A tag whose release is already published is either complete (nothing to do)
# or can never be completed: the run fails and the version has to move on.
#
# MAC_SKIPPED=1 means GitHub had no Mac for this run (scripts/mac-gate.mjs). The
# release then goes out without a Mac update, and carries the last release's Mac
# downloads so that the links to them keep working.
set -euo pipefail

# GitHub's upload endpoint can return a 502 and leave a starter asset behind.
# Retry individual operations; uploads use --clobber so a partial one is replaced.
retry() {
  local delay
  for delay in 5 15 30; do
    if "$@"; then return 0; fi
    echo "GitHub release operation failed; retrying in ${delay}s" >&2
    sleep "$delay"
  done
  "$@"
}

stable=0
if [[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  stable=1
fi

work=release-check-work
rm -rf "$work"
mkdir -p "$work"

# none, draft or published. Any other answer from gh stops the run rather than
# being read as "no release yet".
release_state() {
  local out
  if out="$(gh release view "$TAG" --json isDraft --jq 'if .isDraft then "draft" else "published" end' 2> "$work/view.err")"; then
    echo "$out"
  elif grep -qi 'release not found' "$work/view.err"; then
    echo none
  else
    cat "$work/view.err" >&2
    return 1
  fi
}

# The release's uploaded asset names, and its latest.json when it has one.
# Called under retry, so each step returns its own failure.
fetch_release() {
  gh release view "$TAG" --json assets --jq '.assets[] | select(.state == "uploaded") | .name' > "$work/remote-names" || return
  rm -rf "$work/remote"
  if grep -qxF latest.json "$work/remote-names"; then
    gh release download "$TAG" --pattern latest.json --dir "$work/remote" --clobber || return
  fi
}

check_fetched() {
  local args=()
  # A published release without the Mac update was made without a Mac, and is
  # as complete as it will ever be.
  if [ "${MAC_SKIPPED:-}" = 1 ] || { [ "$state" = published ] && grep -q . "$work/remote-names" \
    && ! grep -qxF OpenRemote-universal.app.tar.gz "$work/remote-names"; }; then
    args+=(--without-mac)
  fi
  args+=("$TAG" "$GITHUB_REPOSITORY" "$work/remote-names")
  if [ -f "$work/remote/latest.json" ]; then
    args+=("$work/remote/latest.json")
  fi
  node scripts/release-check.mjs "${args[@]}"
}

closed() {
  echo "publish: ${TAG} already has a published release that lacks the files above. Published releases in this repository are immutable, so GitHub will not take them into it, and no run of this workflow can complete it. Bump the version in the manifests and tag the next one; never create a release for a v* tag by hand." >&2
  exit 1
}

state="$(retry release_state)"

if [[ "${1:-}" == --preflight ]]; then
  if [ "$state" = published ]; then
    retry fetch_release
    check_fetched || closed
    echo "preflight: ${TAG} is already published with every platform; nothing is rebuilt"
    echo "skip=1" >> "$GITHUB_OUTPUT"
  else
    echo "preflight: ${TAG} has no published release yet (${state}); every platform builds"
  fi
  exit 0
fi

if [ "$state" = published ]; then
  retry fetch_release
  check_fetched || closed
  echo "publish: ${TAG} is already published with every platform; nothing to publish"
  exit 0
fi

# The files a Mac user downloads by a version-free name. The update archive is
# not among them: an installed app must not be offered the version it has.
notes="release-notes/${TAG}.md"
if [ "${MAC_SKIPPED:-}" = 1 ]; then
  echo "::warning::GitHub had no Mac for ${TAG}, so it has no new Mac version"
  if [ "$stable" = 1 ]; then
    rm -rf "$work/mac"
    last="$(retry gh api "repos/${GITHUB_REPOSITORY}/releases/latest" --jq .tag_name)"
    retry gh release download "$last" --dir "$work/mac" --clobber \
      --pattern OpenRemote-universal.dmg --pattern '*-macos-universal' --pattern '*-macos-universal.sig'
    cp "$work/mac"/* assets/
  fi
  { cat "$notes"; printf '\n**Mac:** this release has no new Mac version. The Mac downloads here are the previous one, and installed Mac apps stay on it until the next release.\n'; } > "$work/notes.md"
  notes="$work/notes.md"
fi

# One MCP bundle of the three rma-mcp binaries, which the MCP Registry points
# at (.github/workflows/mcp-registry.yml). It is packed here because the
# published release takes no new file; a missing binary stops the run.
if compgen -G 'assets/rma-mcp-*' > /dev/null; then
  node scripts/mcp-bundle.mjs pack "$TAG" assets
fi

# The RMA- names are the public download links: the same bytes as the
# OpenRemote- name each one sits beside, which installed apps and feeds use.
for name in OpenRemote-Setup-x64.exe OpenRemote-Setup-x64.msi \
            OpenRemote-x86_64.AppImage OpenRemote-amd64.deb \
            OpenRemote-universal.dmg OpenRemote-universal.apk \
            OpenRemote-arm64.apk OpenRemote-armv7.apk; do
  if [ -s "assets/$name" ]; then
    ln -f "assets/$name" "assets/RMA-${name#OpenRemote-}"
  fi
done

# The in-app updater's latest.json, for a stable version tag only (vX.Y.Z): the
# app reads `releases/latest`, which a pre-release must not steer. It is
# written from the signatures the platform jobs staged beside their update
# files, and goes into the draft with them.
rm -f latest.json
if [[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  mkdir -p sigs
  for name in OpenRemote-Setup-x64.exe OpenRemote-x86_64.AppImage \
              OpenRemote-universal.app.tar.gz; do
    if [ -f "assets/${name}.sig" ] && [ -f "assets/${name}" ]; then
      cp "assets/${name}.sig" "sigs/${name}.sig"
    fi
  done
  # The update delta, when this run made one: the record that names its
  # files, and their signatures beside the installer's.
  if [ -f assets/OpenRemote-Setup-x64.delta.json ]; then
    cp assets/OpenRemote-Setup-x64.delta.json sigs/delta.json
    for name in OpenRemote-Setup-x64.update.zst OpenRemote-Setup-x64.patch.zst; do
      if [ -f "assets/${name}.sig" ]; then
        cp "assets/${name}.sig" "sigs/${name}.sig"
      fi
    done
  fi
  # Without signatures there is no feed to write; the check below names it.
  if compgen -G 'sigs/*.sig' > /dev/null; then
    node scripts/updater-manifest.mjs "$TAG" "$GITHUB_REPOSITORY" sigs > latest.json
    cat latest.json
  fi
fi

assets=()
while IFS= read -r file; do
  assets+=("$file")
done < <(find assets -maxdepth 1 -type f \
  \( -name '*.msi' -o -name '*.exe' -o -name '*.AppImage' -o -name '*.deb' \
     -o -name '*.dmg' -o -name '*.apk' -o -name 'openremote-daemon-linux-*' \
     -o -name 'openremote-daemon-macos-universal' \
     -o -name 'rma-cli-*' -o -name 'rma-mcp-*' -o -name 'rma-mcp.mcpb' \
     -o -name 'LICENSE' -o -name 'THIRD-PARTY_NOTICES.md' -o -name 'SHA256SUMS' \
     -o -name 'SHA256SUMS-portable-windows-x64' -o -name 'SHA256SUMS-cli-*' \
     -o -name '*.app.tar.gz' -o -name '*.sig' -o -name '*.update.zst' -o -name '*.patch.zst' \) | sort)
if [ -f latest.json ]; then
  assets+=(latest.json)
fi

# What this run built must already be a complete release: a gap found here
# costs nothing, because nothing has been created yet.
local_check=()
if [ "${MAC_SKIPPED:-}" = 1 ]; then
  local_check+=(--without-mac)
fi
local_check+=("$TAG" "$GITHUB_REPOSITORY" "$work/local-names")
printf '%s\n' "${assets[@]##*/}" > "$work/local-names"
if [ -f latest.json ]; then
  local_check+=(latest.json)
fi
if ! node scripts/release-check.mjs "${local_check[@]}"; then
  echo "publish: nothing was created; this run did not build everything ${TAG} needs" >&2
  exit 1
fi

# The npm channel's pair is deliberately outside the check: it is a second
# door to the app, and a gap there must not hold back the installers. It is
# named here so a release that ships without it says so in the run.
for name in OpenRemote-windows-x64.exe openremote-daemon-windows-x64.exe \
            SHA256SUMS-portable-windows-x64; do
  if [ ! -f "assets/$name" ]; then
    echo "::warning::${TAG} has no ${name}, so the npm channel will not offer this release"
  fi
done

# A draft is private and takes files; a draft left by an interrupted run of
# this job is completed rather than created again.
create_draft() {
  local now
  now="$(release_state)" || return
  if [ "$now" = none ]; then
    gh release create "$TAG" --draft --verify-tag \
      --title "RMA ${TAG#v}" \
      --notes-file "$notes" || return
  fi
}
retry create_draft

for file in "${assets[@]}"; do
  retry gh release upload "$TAG" --clobber "$file"
done

# The draft as GitHub holds it, checked again: publishing makes it final.
retry fetch_release
if ! check_fetched; then
  echo "publish: the draft of ${TAG} is incomplete after the upload, so it stays a draft; re-run this job" >&2
  exit 1
fi

if [ "$stable" = 1 ]; then
  retry gh release edit "$TAG" --draft=false --latest
else
  retry gh release edit "$TAG" --draft=false --prerelease
fi

# `releases/latest` is what the download links and the app's feed follow, so a
# stable release that it does not resolve to has not shipped.
latest_seen=""
latest_is_tag() {
  latest_seen="$(gh api "repos/${GITHUB_REPOSITORY}/releases/latest" --jq .tag_name)" || return
  [ "$latest_seen" = "$TAG" ]
}
if [ "$stable" = 1 ] && ! retry latest_is_tag; then
  echo "publish: ${TAG} is published, but releases/latest resolves to ${latest_seen:-nothing}, so the download links and the app's feed still serve that release" >&2
  exit 1
fi
echo "publish: ${TAG} is live"
