#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMAGE_TAG="backsplice-rr-dev:ubuntu24.04"

if ! docker image inspect "${IMAGE_TAG}" >/dev/null 2>&1; then
  docker build -t "${IMAGE_TAG}" - <<'DOCKERFILE'
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y \
    build-essential curl git pkg-config libssl-dev \
    rr gdb lldb python3-dev python3-venv python3-pip \
    && rm -rf /var/lib/apt/lists/*
DOCKERFILE
fi

exec docker run --rm -it \
  --privileged \
  --cap-add=SYS_PTRACE \
  --cap-add=PERFMON \
  --security-opt seccomp=unconfined \
  -v "${REPO_ROOT}:/workspace" \
  -w /workspace \
  "${IMAGE_TAG}" \
  "${@:-bash}"
