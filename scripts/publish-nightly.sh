#!/usr/bin/env bash
# Publish already-built nightly installers. Run from the repository root.
set -euo pipefail

# GitHub's upload endpoint can return a 502 and leave a starter asset behind.
# Retry individual files with --clobber so a partial upload can be replaced.
retry() {
  local delay
  for delay in 5 15 30; do
    if "$@"; then return 0; fi
    echo "GitHub release operation failed; retrying in ${delay}s" >&2
    sleep "$delay"
  done
  "$@"
}

installers=(
  OpenRemote-Nightly-Setup-x64.exe
  OpenRemote-Nightly-Setup-x64.exe.sig
  OpenRemote-Nightly-x86_64.AppImage
  OpenRemote-Nightly-x86_64.AppImage.sig
  OpenRemote-Nightly-universal.apk
  OpenRemote-Nightly-arm64.apk
  OpenRemote-Nightly-armv7.apk
)
for name in "${installers[@]}"; do
  if [ ! -s "assets/$name" ]; then
    echo "::error::missing nightly asset: $name"
    exit 1
  fi
done
for kind in update patch; do
  name="OpenRemote-Nightly-Setup-x64.${kind}.zst"
  if [ -e "assets/$name" ] || [ -e "assets/$name.sig" ]; then
    test -s "assets/$name" && test -s "assets/$name.sig" || exit 1
    installers+=("$name" "$name.sig")
  fi
done
test -s latest.json

ensure_release() {
  if ! gh release view "$1" --json isDraft --jq .isDraft 2>/dev/null; then
    gh release create "$1" --target "$SHA" --draft --prerelease \
      --title "$title" --notes-file nightly-notes.md >&2 || return
    echo true
  fi
}

upload_installers() {
  local tag=$1 name
  for name in "${installers[@]}"; do
    retry gh release upload "$tag" --clobber "assets/$name"
    case "$name" in
      *.exe|*.AppImage|*.apk)
        # Dated manifests and older APKs still use the legacy asset name.
        local alias="RMA-${name#OpenRemote-}"
        ln "assets/$name" "assets/$alias"
        retry gh release upload "$tag" --clobber "assets/$alias"
        ;;
    esac
  done
}

dated="nightly-$STAMP"
title="RMA nightly $VERSION"
check_manifest() {
  node -e 'if (require("./latest.json").version !== process.env.VERSION) throw Error("Nightly manifest version mismatch")'
}

# A published release and its assets may be immutable. Complete the draft first;
# on rerun, read its original manifest rather than promote rebuilt signatures.
dated_draft="$(retry ensure_release "$dated")"
if [[ "$dated_draft" == false ]]; then
  retry gh release download "$dated" --pattern latest.json --clobber
else
  check_manifest
  upload_installers "$dated"
  retry gh release upload "$dated" --clobber latest.json
  retry gh release edit "$dated" --draft=false
fi
check_manifest

# Update only the feed branch, never a published release. A read of the exact
# current blob yields both its version and the SHA GitHub uses for the write.
repo="repos/$GITHUB_REPOSITORY"
branch=nightly-feed
ref="refs/heads/$branch"
publish_feed() {
  local existing feed_sha previous content
  local -a update_args=(--method PUT "$repo/contents/latest.json" -f branch="$branch")
  existing="$(gh api "$repo/git/matching-refs/heads/$branch" --jq '.[] | select(.ref == "refs/heads/nightly-feed") | .ref')" || return
  if [[ "$existing" != "$ref" ]]; then
    gh api --method POST "$repo/git/refs" -f ref="$ref" -f sha="$SHA" > /dev/null || return
  fi
  feed_sha="$(gh api "$repo/contents?ref=$branch" --jq '.[] | select(.name == "latest.json") | .sha')" || return
  if [[ -n "$feed_sha" ]]; then
    previous="$(gh api "$repo/git/blobs/$feed_sha" --jq .content |
      node -pe 'JSON.parse(Buffer.from(require("node:fs").readFileSync(0, "utf8"), "base64")).version')" || return
    # Advance the feed only when this build is strictly newer in both SemVer
    # (for desktop Tauri updater) and UTC stamp (for Android versionCode).
    if node -e '
      const prev = process.argv[1];
      const next = process.argv[2];
      const re = /^(\d+)\.(\d+)\.(\d+)-nightly\.(\d{12})$/;
      const p = re.exec(prev);
      const n = re.exec(next);
      if (!p || !n) process.exit(1);
      const prevStamp = p[4];
      const nextStamp = n[4];
      const cmp = [1, 2, 3].map((i) => Number(n[i]) - Number(p[i])).find((d) => d !== 0)
        ?? (nextStamp === prevStamp ? 0 : nextStamp > prevStamp ? 1 : -1);
      process.exit(cmp <= 0 || nextStamp <= prevStamp ? 0 : 1);
    ' "$previous" "$VERSION"; then
      echo "Leaving current nightly feed in place: $previous"
      return 0
    fi
    update_args+=(-f sha="$feed_sha")
  fi
  content="$(node -pe 'require("node:fs").readFileSync("latest.json").toString("base64")')" || return
  gh api "${update_args[@]}" \
    -f message="Publish RMA nightly $VERSION feed" -f content="$content" \
    > /dev/null
}

retry publish_feed
