# syntax=docker/dockerfile:1
FROM node:22-bookworm-slim AS frontend
WORKDIR /build/ssg
COPY ssg/package*.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --registry=https://registry.npmjs.org
COPY ssg/ ./
COPY shared/ /build/shared/
COPY api/resources/ /build/api/resources/
COPY scripts/pack-resources.mjs /build/scripts/
COPY LICENSE /build/LICENSE
ARG RELEASE_VERSION
RUN npm run build && node ../scripts/pack-resources.mjs dist /build/resources.pak

FROM rust:1.91-bookworm AS backend
WORKDIR /build/api
ARG LATEST_JSON_URLS
ARG RELEASE_VERSION
RUN --mount=type=bind,target=/build \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/target \
    cargo build --target-dir /target --release --locked --bin studio-server && cp /target/release/studio-server /usr/local/bin/

FROM scratch AS studio-files
COPY --from=backend /usr/local/bin/studio-server /usr/local/bin/studio-server
COPY --from=frontend /build/resources.pak /app/resources.pak

FROM python:3.12-slim-bookworm AS base
WORKDIR /app
ENV STUDIO_RESOURCE_PACK=/app/resources.pak STUDIO_DATA_DIR=/data STUDIO_HOST=0.0.0.0
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl ffmpeg openssh-client \
    && rm -rf /var/lib/apt/lists/*
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s CMD curl --fail --silent http://127.0.0.1:8000/api/health > /dev/null
CMD ["studio-server"]

FROM base AS external
COPY --from=studio-files / /

FROM base AS gpu
ARG TORCH_SOURCE=auto
RUN apt-get update && apt-get install -y --no-install-recommends git libgomp1 \
    && rm -rf /var/lib/apt/lists/*
RUN --mount=type=cache,target=/root/.cache/pip \
    --mount=type=bind,source=shared/comfy.json,target=/app/comfy.json \
    --mount=type=bind,source=api/src/instances/environment.py,target=/app/environment.py \
    python -B - <<'PY'
import json, os, subprocess, sys
from pathlib import Path
from environment import install_pip, install_program, source_indexes

config = json.loads(Path("comfy.json").read_text())
root = Path("/opt/ComfyUI")
install_program(root, config["comfyui"]["archive_urls"])
pip, torch = config["pip"], config["torch"]
install_pip(sys.executable, source_indexes(torch, os.environ["TORCH_SOURCE"], "cuda"), *torch["packages"])
install_pip(sys.executable, source_indexes(pip, pip["default"]), "-r", root / "requirements.txt")
subprocess.run([sys.executable, "-m", "pip", "check"], check=True)
PY
ENV COMFYUI_DIR=/opt/ComfyUI \
    COMFYUI_AUTO_START=open \
    COMFYUI_ARGS="--base-directory /data/engine --models-directory /opt/ComfyUI/models" \
    NVIDIA_VISIBLE_DEVICES=all NVIDIA_DRIVER_CAPABILITIES=compute,utility
COPY --from=studio-files / /
