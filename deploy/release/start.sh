#!/bin/sh
set -eu
cd -- "$(dirname -- "$0")"
os=$(uname -s)
if [ "$os" != "${1:-$os}" ]; then
  echo "Choose the startup script for $os." >&2
  exit 1
fi
case "$os" in
  Darwin) platform=darwin ;;
  Linux) platform=linux ;;
  *) echo "Unsupported system: $os" >&2; exit 1 ;;
esac
case "$(uname -m)" in
  x86_64|amd64) arch=amd64 ;;
  aarch64|arm64) arch=arm64 ;;
  *) echo "Unsupported architecture: $(uname -m)" >&2; exit 1 ;;
esac
server="./bin/server_${platform}_$arch"

if [ ! -f .env ]; then
  cp .env.example .env
fi
# Never run configuration values as shell commands.
cr=$(printf '\r')
while IFS= read -r line || [ -n "$line" ]; do
  line=${line%"$cr"}
  case "$line" in ''|\#*) continue ;; esac
  key=${line%%=*}
  case "$line" in *=*) ;; *) echo "Expected KEY=value in .env" >&2; exit 1 ;; esac
  case "$key" in
    ''|[0-9]*|*[!a-zA-Z0-9_]*) echo "Invalid setting name in .env" >&2; exit 1 ;;
  esac
  export "$key=${line#*=}"
done < .env

export STUDIO_RESOURCE_PACK=./bin/resources.pak
if [ ! -f "$server" ] || [ ! -f "$STUDIO_RESOURCE_PACK" ]; then
  echo "Missing workspace files. Extract the complete release archive." >&2
  exit 1
fi
chmod +x "$server"
exec "$server"
