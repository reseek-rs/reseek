# the packages and features of every cargo build the gate makes: with one set, a build after
# `just test` finds everything compiled
tested := "--workspace --all-features"

# the licenses of the third-party code the programs and the UI ship, which `just licenses` writes
notices := "web/src/lib/licenses/third-party.json"

# the targets the release binaries and the nix package are built for, whose crates the notices list
notice_targets := "x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-apple-darwin aarch64-apple-darwin"

# what the dev recipes run keeps its files here, gitignored: the daemon its config, data and logs,
# soulfind its database
devdir := justfile_directory() / ".dev"

default:
    @just --list

[doc("dev-daemon and dev-web side by side in zellij")]
dev: web-install
    #!/usr/bin/env bash
    set -euo pipefail
    layout="{{ justfile_directory() }}/zellij_dev_layout.kdl"
    if command -v zellij > /dev/null; then
      if [ -n "${ZELLIJ:-}" ]; then
        exec zellij action new-tab --layout "$layout" --cwd "{{ justfile_directory() }}" --name reseek
      fi
      exec zellij --layout "$layout"
    fi
    trap 'kill 0' EXIT
    {{ just_executable() }} --justfile {{ justfile() }} dev-daemon &
    {{ just_executable() }} --justfile {{ justfile() }} dev-web

# crates/reseek-bin/dev-flags is shared with the cli tests
[doc("the daemon without its built-in ui, restarted on change")]
dev-daemon:
    #!/usr/bin/env bash
    set -euo pipefail
    watchexec --restart --watch crates --exts rs,toml -- cargo run -p reseek-bin -- --app-dir "{{ devdir }}/daemon" $(cat crates/reseek-bin/dev-flags) &
    watch=$!
    # watchexec passes a hangup on to the daemon, which reloads its configuration on one, so a
    # closed terminal would leave both running; it stops watchexec here instead
    trap 'kill -TERM "$watch"' HUP
    wait "$watch" || wait "$watch"

# the vite ui, proxying the api to the daemon
dev-web: web-install
    pnpm --dir web dev

# the vite ui with every api answer made up in web/demo, no daemon needed
demo: web-install
    pnpm --dir web dev --mode demo

# the built ui with every api answer made up in web/demo, for judging speed without a daemon
demo-release: web-build
    pnpm --dir web preview --mode demo

# pnpm build, then cargo build --release (cargo never runs pnpm)
build: web-build
    cargo build --release

[doc("the static release binaries for linux amd64 and arm64, or the ones named, into dist/")]
release *ARCHES="amd64 arm64":
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p dist
    for arch in {{ ARCHES }}; do
      out="$(nix build --no-link --print-out-paths ".#release-$arch")"
      install -m755 "$out/bin/reseek" "dist/reseek-linux-$arch"
      install -m755 "$out/bin/reseek-agent" "dist/reseek-agent-linux-$arch"
    done
    install -m644 {{ notices }} dist/reseek-third-party-licenses.json

[doc("run the release binaries for PLATFORM in dist/ and wait for the daemon's /health")]
release-check PLATFORM:
    #!/usr/bin/env bash
    set -euo pipefail
    dist/reseek-{{ PLATFORM }} --version
    dist/reseek-agent-{{ PLATFORM }} --version
    app="$(mktemp -d)"
    RESEEK_PASSWORD=release-check RESEEK_USERS_COUNTRY_DATABASE=off dist/reseek-{{ PLATFORM }} --app-dir "$app" --no-logo \
      --no-https --no-version-check --http-ip-address 127.0.0.1 --http-port 5039 &
    daemon=$!
    trap 'kill "$daemon" 2> /dev/null || true; rm -rf "$app"' EXIT
    for _ in $(seq 60); do
      if ! kill -0 "$daemon" 2> /dev/null; then break; fi
      if curl -fsS http://127.0.0.1:5039/health > /dev/null 2>&1; then exit 0; fi
      sleep 1
    done
    echo "dist/reseek-{{ PLATFORM }} did not answer /health within 60 seconds" >&2
    exit 1

[doc("the universal macos binaries into dist/, on a mac")]
release-macos: web-build
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p dist
    for target in x86_64-apple-darwin aarch64-apple-darwin; do
      rustup target add "$target"
      cargo build --profile dist -p reseek-bin --target "$target"
    done
    for program in reseek reseek-agent; do
      lipo -create -output "dist/$program-macos-universal" \
        "target/x86_64-apple-darwin/dist/$program" "target/aarch64-apple-darwin/dist/$program"
    done
    install -m644 {{ notices }} dist/reseek-third-party-licenses.json

# the container image `reseek` from the release binaries, with podman or docker
docker: release
    #!/usr/bin/env bash
    set -euo pipefail
    runtime="$(command -v podman || command -v docker)"
    context="$(mktemp -d)"
    trap 'rm -rf "$context"' EXIT
    for arch in amd64 arm64; do cp "dist/reseek-linux-$arch" "$context/reseek-$arch"; done
    cp dist/reseek-third-party-licenses.json docker/entrypoint.sh "$context/"
    # podman writes OCI images by default, which have no HEALTHCHECK
    format=()
    if [ "$(basename "$runtime")" = podman ]; then format=(--format docker); fi
    "$runtime" build "${format[@]}" -f docker/Dockerfile -t reseek "$context"

# the password gets past the refusal of a default login the image's web server would otherwise meet
[doc("build the container image, start it and wait for /health")]
docker-check: docker
    #!/usr/bin/env bash
    set -euo pipefail
    runtime="$(command -v podman || command -v docker)"
    id="$("$runtime" run -d -e RESEEK_PASSWORD=docker-check -e RESEEK_USERS_COUNTRY_DATABASE=off reseek)"
    trap '"$runtime" rm -f "$id" > /dev/null' EXIT
    for _ in $(seq 60); do
      if [ "$("$runtime" inspect -f '{{{{.State.Running}}' "$id")" != true ]; then break; fi
      if "$runtime" exec "$id" wget -q -O /dev/null http://localhost:5030/health; then exit 0; fi
      sleep 1
    done
    "$runtime" logs "$id" >&2
    echo "the image did not answer /health within 60 seconds" >&2
    exit 1

# only the ui into web/build
web-build: web-install
    pnpm --dir web build

# cargo nextest, the doc examples nextest does not run, then vitest
test: web-install
    cargo nextest run {{ tested }}
    cargo test {{ tested }} --doc
    @[ -n "$({{ just_executable() }} --justfile {{ justfile() }} soulfind-bin)" ] || echo "soulfind not found at SOULFIND_BIN or on PATH: the soulfind suites were skipped"
    pnpm --dir web test

# every other build of the gate turns on every feature, the test harnesses among them, so only
# this one sees shipped code that needs one of them
[doc("type-check the programs with the features they ship with")]
shipped-check:
    cargo check -p reseek-bin --bins

[doc("formatting, clippy, the programs as they ship, the crates allowed the HTTP framework, the fuzz targets and their lockfile, the UI's linters and types, the workflows, and the generated files up to date")]
lint: web-install
    cargo fmt --all --check
    cargo fmt --manifest-path fuzz/Cargo.toml --all --check
    {{ just_executable() }} --justfile {{ justfile() }} fuzz-check
    cargo clippy {{ tested }} --all-targets -- -D warnings
    {{ just_executable() }} --justfile {{ justfile() }} shipped-check
    cargo deny check bans
    pnpm --dir web lint
    pnpm --dir web check
    pnpm --dir web api-check
    actionlint
    @view="$({{ just_executable() }} --justfile {{ justfile() }} config-view)" \
      || { echo "the settings fixture could not be generated" >&2; exit 1; }; \
      printf '%s\n' "$view" | diff -u web/src/lib/config/fixtures/view.json - >&2 \
      || { echo "web/src/lib/config/fixtures/view.json is stale, run \`just config-fixture\`" >&2; exit 1; }
    @notices="$({{ just_executable() }} --justfile {{ justfile() }} notices-json)" \
      || { echo "the license notices could not be generated" >&2; exit 1; }; \
      printf '%s\n' "$notices" | diff -u {{ notices }} - >&2 \
      || { echo "{{ notices }} is stale, run \`just licenses\`" >&2; exit 1; }

# regenerate api/openapi.json from the handlers, then web/src/lib/api/schema.d.ts from it
api: web-install
    cargo run -q -p reseek --example openapi > api/openapi.json
    pnpm --dir web api

# regenerate web/src/lib/config/fixtures/view.json, the settings view of the default configuration
config-fixture:
    @view="$({{ just_executable() }} --justfile {{ justfile() }} config-view)" || exit 1; \
      printf '%s\n' "$view" > web/src/lib/config/fixtures/view.json

# the test profile, where `just test` has already compiled what the example needs
[private]
config-view:
    @cargo build -q {{ tested }} --profile test --example config_view
    @"${CARGO_TARGET_DIR:-target}/debug/examples/config_view"

[doc("regenerate the licenses of the crates the programs link and the npm packages the UI bundles")]
licenses:
    @notices="$({{ just_executable() }} --justfile {{ justfile() }} notices-json)" || exit 1; \
      printf '%s\n' "$notices" > {{ notices }}

# the crates come from cargo-about, less the proc macros and what only they use, which cargo tree
# leaves out; the npm packages from a UI build, whose output goes to stderr. cargo-about prints
# nothing on a clean run, so what it prints, such as a clarification whose file changed, fails it
[private]
notices-json: web-install
    #!/usr/bin/env bash
    set -euo pipefail
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    targets=()
    for target in {{ notice_targets }}; do targets+=(--target "$target"); done
    status=0
    cargo about generate --locked --format json -m crates/reseek-bin/Cargo.toml "${targets[@]}" \
      -o "$work/cargo.json" 2> "$work/about.log" || status=$?
    if [ "$status" != 0 ] || [ -s "$work/about.log" ]; then cat "$work/about.log" >&2; exit 1; fi
    cargo tree --locked -p reseek-bin -e normal,no-proc-macro "${targets[@]}" --prefix none \
      --format '{p}' > "$work/tree.txt"
    RESEEK_WEB_LICENSES="$work/npm.json" pnpm --dir web build >&2
    node web/scripts/licenses/main.ts "$work/cargo.json" "$work/tree.txt" "$work/npm.json"

# the daemon is the one the test build writes: a plain cargo build leaves out the
# dev-dependencies, whose features change what it compiles. building the examples takes them in,
# without the test binaries
[doc("the built UI served by the daemon, driven in a browser")]
web-e2e:
    #!/usr/bin/env bash
    set -euo pipefail
    chromium="$({{ just_executable() }} --justfile {{ justfile() }} chromium-bin)"
    if [ -z "$chromium" ]; then
      echo "web-e2e skipped: no chromium at CHROMIUM_BIN or on PATH"
      exit 0
    fi
    {{ just_executable() }} --justfile {{ justfile() }} web-build
    cargo build {{ tested }} --profile test --bins --examples
    CHROMIUM_BIN="$chromium" pnpm --dir web e2e

# what the perf scenarios write: results.json, each scenario's profile and trace with
# PERF_PROFILE=1, the daemon's trace, and the baseline `just web-perf-baseline` saves
perf_results := justfile_directory() / "web/test-results/perf"

# the UI is built with source maps, so a profile names functions. the daemon is the release
# build, as the test build's API times mislead, on an application directory the seed example
# fills, tracing its own work. PERF_CPU sets how many times slower the browser's CPU runs (4),
# PERF_PROFILE=1 saves a CPU profile and a trace of each scenario
[doc("the scenarios that measure the UI in a browser, then their table; run by hand rather than in ci, as timings depend on the machine")]
web-perf:
    #!/usr/bin/env bash
    set -euo pipefail
    chromium="$({{ just_executable() }} --justfile {{ justfile() }} chromium-bin)"
    if [ -z "$chromium" ]; then
      echo "web-perf skipped: no chromium at CHROMIUM_BIN or on PATH"
      exit 0
    fi
    PERF=1 {{ just_executable() }} --justfile {{ justfile() }} web-build
    cargo build --release -p reseek-bin
    cargo build --release -p reseek --features testing --example seed
    target="${CARGO_TARGET_DIR:-{{ justfile_directory() }}/target}"
    rm -f "{{ perf_results }}/results.json"
    # a scenario that fails its bound still leaves the others' figures to read
    status=0
    CHROMIUM_BIN="$chromium" PERF_RESULTS="{{ perf_results }}" E2E_BIN="$target/release/reseek" E2E_SEED="$target/release/examples/seed" E2E_PROFILE="{{ perf_results }}/daemon.trace.json" pnpm --dir web perf || status=$?
    {{ just_executable() }} --justfile {{ justfile() }} web-perf-table
    exit "$status"

# what the last `just web-perf` measured and, once a baseline is saved, how far each figure moved
web-perf-table:
    node web/scripts/perf-table.ts "{{ perf_results }}"

# keeps the last `just web-perf` as what later runs are compared with
web-perf-baseline:
    cp "{{ perf_results }}/results.json" "{{ perf_results }}/baseline.json"

# prints the browser the Playwright recipes drive: CHROMIUM_BIN, else chromium on PATH, else
# nothing, which the callers take as a skip
[private]
chromium-bin:
    @echo "${CHROMIUM_BIN:-$(command -v chromium || true)}"

[private]
web-install:
    pnpm --dir web install --frozen-lockfile --prefer-offline --silent

# prints the soulfind to test against: SOULFIND_BIN, else soulfind on PATH, else nothing, which
# the callers take as a skip; with SOULFIND_REQUIRED=1 a missing soulfind fails instead
[private]
soulfind-bin:
    #!/usr/bin/env bash
    set -euo pipefail
    soulfind="${SOULFIND_BIN:-$(command -v soulfind || true)}"
    if [ -z "$soulfind" ] && [ "${SOULFIND_REQUIRED:-}" = 1 ]; then
      echo "SOULFIND_REQUIRED=1 but soulfind is neither at SOULFIND_BIN nor on PATH" >&2
      exit 1
    fi
    echo "$soulfind"

# the gate for every push; ci.yml runs it as `lint test` and `web-e2e` side by side
ci: lint test web-e2e

# with the hash blank the build of the packages fails and its error carries the hash
[doc("rewrite the hash of the UI's packages in nix/web.nix, after web/pnpm-lock.yaml changes")]
web-hash:
    #!/usr/bin/env bash
    set -euo pipefail
    old="$(sed -n 's|.*hash = "\(sha256-[^"]*\)".*|\1|p' nix/web.nix)"
    sed -i 's|hash = "sha256-[^"]*"|hash = ""|' nix/web.nix
    log="$( { nix build --no-link .#web.pnpmDeps 2>&1 || true; } )"
    hash="$(sed -n '/got: *sha256-/{s/.*got: *\(sha256-[^ ]*\).*/\1/p;q;}' <<< "$log")"
    sed -i "s|hash = \"\"|hash = \"${hash:-$old}\"|" nix/web.nix
    if [ -z "$hash" ]; then printf '%s\n' "$log" >&2; exit 1; fi
    echo "$hash"

[doc("the nix package and the flake's checks")]
flake-check:
    nix flake check -L

# nix/relay-test.nix, which needs KVM and runs on x86_64 Linux only
[doc("relay mode across NixOS VMs: soulfind, the daemon behind nginx, an agent and a peer")]
vm-test:
    nix build --no-link -L .#relay-test

# soulfind on its default port 2242 with its data under .dev/soulfind, for trying things by hand
soulfind:
    mkdir -p "{{ devdir }}/soulfind"
    "${SOULFIND_BIN:-soulfind}" -p 2242 -d "{{ devdir }}/soulfind/soulfind.db"

# the fuzz recipes but fuzz-check need nightly cargo and cargo-fuzz: run them inside
# `nix develop .#fuzz`

# the ALAC tone is choon's, from the copy of the crate cargo keeps. fuzz/seeds holds an example of
# each relay message, whose names and fields the fuzzer does not find by chance
[doc("copy the seed inputs into fuzz/corpus/<target>")]
fuzz-seed:
    #!/usr/bin/env bash
    set -euo pipefail
    manifest="$(cargo metadata --format-version 1 | jq -r '.packages[] | select(.name == "choon") | .manifest_path')"
    mkdir -p fuzz/corpus/wav_stream
    cp "$(dirname "$manifest")/src/fixtures/tone.m4a" fuzz/corpus/wav_stream/
    cp -r fuzz/seeds/. fuzz/corpus/

# the fuzz crate is a workspace of its own with a committed lockfile. it starts as a copy of the
# main one, so the targets build against the versions the daemon ships with, and cargo drops what
# the targets do not use and adds the fuzz crates
[doc("rewrite fuzz/Cargo.lock from Cargo.lock; run it after a dependency changes")]
fuzz-lock:
    cp Cargo.lock fuzz/Cargo.lock
    cargo metadata --format-version 1 --manifest-path fuzz/Cargo.toml > /dev/null

# the gate only needs to know the targets still compile against the crates they fuzz, which the
# stable toolchain answers, and that a crate in both lockfiles is the same version in both. the
# lockfile is not regenerated here: that would take a new release of a fuzz crate as a difference
[doc("type-check the fuzz targets and check their lockfile against Cargo.lock")]
fuzz-check:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo check --locked --manifest-path fuzz/Cargo.toml --all-targets
    packages() { grep -A1 '^name = ' "$1" | grep -v '^--$' | paste - - | sort -u; }
    names() { packages "$1" | cut -f1 | sort -u; }
    stale="$(comm -13 <(packages Cargo.lock) <(packages fuzz/Cargo.lock) | cut -f1 | sort -u \
      | comm -12 - <(names Cargo.lock))"
    if [ -n "$stale" ]; then
      printf '%s\n' "$stale" >&2
      echo "fuzz/Cargo.lock is stale, run \`just fuzz-lock\`" >&2
      exit 1
    fi

# run one fuzz target, indefinitely unless SECONDS is given
fuzz TARGET SECONDS="": fuzz-seed
    cargo fuzz run {{ TARGET }} {{ if SECONDS == "" { "" } else { "-- -max_total_time=" + SECONDS } }}

# split HOURS evenly across every fuzz target
fuzz-all HOURS: fuzz-seed
    #!/usr/bin/env bash
    set -euo pipefail
    targets=$(cargo fuzz list)
    count=$(echo "$targets" | wc -l)
    per_target=$(( {{ HOURS }} * 3600 / count ))
    for target in $targets; do
      cargo fuzz run "$target" -- -max_total_time="$per_target"
    done
