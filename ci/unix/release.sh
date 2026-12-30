#!/usr/bin/env bash
# What each target of a release made without GitHub Actions builds
# (scripts/publish-release.sh; the contract is at the top of
# ../devtools/release/publish-release.sh). It makes what
# .github/workflows/release.yml makes: change the two together. The Windows
# installer is ci/windows/ci.ps1 -Package.
set -euo pipefail

cd "$(dirname "$0")/../.."

# The packaging scripts' python3 has to have tomllib (3.11+), which a Mac's own
# does not.
managed_python() {
  uv python install --quiet 3.13
  PATH="$(dirname "$(uv python find --managed-python 3.13)"):$PATH"
  export PATH
}

case $1 in
  prepare)
    # Built once and embedded by every target but Windows, which builds its own.
    # Its WebAssembly modules' target dirs would only be sent along with it.
    cd frontend
    bun install --frozen-lockfile
    bun run build
    rm -rf node_modules wasm/*/target
    ;;

  linux-amd64 | linux-arm64)
    managed_python
    export ZDESK_PREBUILT_FRONTEND=frontend/dist
    note=linux-x86_64
    if [ "$1" = linux-arm64 ]; then
      note=linux-arm64
      # Runs on 4K, 16K and 64K kernels alike: see release.yml.
      export JEMALLOC_SYS_WITH_LG_PAGE=16
    fi
    bash packaging/build-tarball.sh
    bash packaging/build-native-packages.sh
    cp dist/*.deb dist/*.rpm tmp/release/

    # packaging/Dockerfile compiles nothing: its context is the tarball's tree
    # around the container's own binary.
    tar -xzf "dist/zdesk-$RELEASE_VERSION-$note.tar.gz" -C tmp/image --strip-components=1
    # Newer than the .deb's libc6 dependency (packaging/build-native-packages.sh),
    # the gateway would install where it cannot start.
    needs="$(objdump -T tmp/image/bin/zdesk | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -n 1)"
    echo ">> the gateway needs glibc $needs"
    [ "$(printf '%s\n' "$needs" 2.39 | sort -V | tail -n 1)" = 2.39 ] \
      || { echo "the gateway needs glibc $needs, but the .deb asks for 2.39" >&2; exit 1; }
    ZDESK_CONTAINER_FEATURES=wlshare bash packaging/build-container-binary.sh tmp/image/bin/zdesk
    ;;

  macos-arm64)
    managed_python
    export ZDESK_PREBUILT_FRONTEND=frontend/dist
    bash packaging/build-tarball.sh
    bash packaging/build-native-packages.sh
    cp dist/*.pkg tmp/release/
    ;;

  *) echo "no target $1" >&2; exit 2 ;;
esac
