#!/usr/bin/env bash
set -euo pipefail

source_image=${1:?Pass the existing image name}
mirror_image=${2:?Pass the new image name}
version=${3:?Pass the stable version}

if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Expected a stable version, received $version." >&2
  exit 1
fi

image_digest() {
  docker buildx imagetools inspect --format '{{.Manifest.Digest}}' "$1"
}

digest=$(image_digest "$source_image:$version")
if [[ ! "$digest" =~ ^sha256:[0-9a-f]{64}$ || "$(image_digest "$source_image:latest")" != "$digest" ]]; then
  echo "The published release and the stable image channel disagree. Retry once publishing finishes." >&2
  exit 1
fi

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

if existing=$(image_digest "$mirror_image:$version" 2>"$scratch/inspect.log"); then
  if [[ "$existing" != "$digest" ]]; then
    echo "$mirror_image:$version is already published with a different digest." >&2
    exit 1
  fi
elif grep -qiE 'not found|manifest unknown' "$scratch/inspect.log"; then
  docker buildx imagetools create --tag "$mirror_image:$version" "$source_image@$digest"
else
  cat "$scratch/inspect.log" >&2
  exit 1
fi

[[ "$(image_digest "$mirror_image:$version")" == "$digest" ]]

if [[ "$(image_digest "$source_image:latest")" != "$digest" ]]; then
  echo "The stable channel advanced during the copy. The versioned image is available."
  exit 0
fi

docker buildx imagetools create --tag "$mirror_image:latest" --tag "$mirror_image:main" "$mirror_image@$digest"
[[ "$(image_digest "$mirror_image:latest")" == "$digest" ]]
[[ "$(image_digest "$mirror_image:main")" == "$digest" ]]

printf '{"auths":{"ghcr.io":{}}}\n' > "$scratch/config.json"
if ! docker --config "$scratch" manifest inspect "$mirror_image:latest" >/dev/null 2>&1; then
  echo "::warning::$mirror_image is not anonymously readable. Check the package visibility before switching public stacks."
fi

if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
  printf 'Stable images share the OCI digest `%s`.\n\n- `%s:%s`\n- `%s:%s`\n' \
    "$digest" "$source_image" "$version" "$mirror_image" "$version" >> "$GITHUB_STEP_SUMMARY"
fi
