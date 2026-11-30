#!/bin/sh
# Caddy in front of a gateway under a base path, from Caddy's own image in a
# container, so nothing is installed on the machine running it. Runs in the
# foreground until stopped (Ctrl-C).
#
#     GATEWAY=127.0.0.1:52889 BASE_PATH=/zdesk PROXY_PORT=6123 \
#       tests/base-path-proxy/run.sh
#
# GATEWAY is the gateway's listen address, BASE_PATH its [server].base_path,
# and PROXY_PORT where the site is served; the specs then run against
# ZDESK_PLAYWRIGHT_BASE_URL=http://127.0.0.1:$PROXY_PORT$BASE_PATH/. The
# container shares the host's network, so the gateway is reached on loopback.
# ZDESK_TEST_CONTAINER_RUNTIME picks docker over podman, as for the e2e tests.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
runtime=${ZDESK_TEST_CONTAINER_RUNTIME:-$(command -v podman >/dev/null && echo podman || echo docker)}

exec "$runtime" run --rm --network host \
  -e GATEWAY="${GATEWAY:-127.0.0.1:52380}" \
  -e BASE_PATH="${BASE_PATH:-/zdesk}" \
  -e PROXY_PORT="${PROXY_PORT:-6123}" \
  -v "$here/Caddyfile:/etc/caddy/Caddyfile:ro,Z" \
  docker.io/library/caddy:2 \
  caddy run --config /etc/caddy/Caddyfile --adapter caddyfile
