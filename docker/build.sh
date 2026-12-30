#!/bin/sh
# Builds the image from the repository root and pushes it to Docker Hub, as build.bat does.
# The version tag comes from Cargo.toml. Stops at the first failure, so a failed build pushes nothing.
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="v$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)"

docker build --no-cache -f "$ROOT/docker/Dockerfile" -t "power2all/torrust-actix:$VERSION" -t power2all/torrust-actix:latest "$ROOT"
docker push "power2all/torrust-actix:$VERSION"
docker push power2all/torrust-actix:latest
