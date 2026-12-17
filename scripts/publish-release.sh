#!/usr/bin/env bash
set -euo pipefail

tag=${RELEASE_TAG:?Missing release tag}
archive="temp/artifacts/server-release/ky-studio-${tag#v}-bin.tar.gz"
assets=("$archive" "$archive.sha256" temp/artifacts/desktop-release/dist/*)
for file in "${assets[@]}"; do
  test -s "$file"
done

# A retry must leave an already published release untouched.
if pending=$(gh release view "$tag" --json isDraft,isPrerelease --jq '.isDraft or .isPrerelease'); then
  if [[ "$pending" == false ]]; then
    echo "$tag is already published."
    exit 0
  fi
else
  gh release create "$tag" --verify-tag --draft --prerelease --latest=false \
    --generate-notes --title "Ky Studio ${tag#v}"
fi
gh release upload "$tag" "${assets[@]}" --clobber
if [[ "${RELEASE_AUTO_LATEST:-true}" == true ]]; then
  gh release edit "$tag" --draft=false --prerelease=false --latest
else
  gh release edit "$tag" --draft=false --prerelease --latest=false
fi
