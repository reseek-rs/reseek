# the UI comes from the `web` derivation through WEBUI_DIR, so this build needs no network and no
# pnpm. the dependencies build in a derivation of their own that sees only the lockfile and the
# manifests, so a change to reseek's code reuses them from the store or the binary cache
{
  lib,
  buildPackages,
  craneLib,
  pkg-config,
  cmake,
  perl,
  installShellFiles,
  web,
  version,
  # the commit the build is of, shown beside the version; none outside a git checkout
  revision ? null,
}: let
  fs = lib.fileset;
  cargoArgs = "--locked --package reseek-bin";
  # what the dependencies' build shares with the package's: cargo compiles a dependency again when
  # the environment its build script reads differs
  args = {
    pname = "reseek";
    inherit version;
    src = fs.toSource {
      root = ../.;
      fileset = fs.unions [
        ../Cargo.toml
        ../Cargo.lock
        ../rustfmt.toml
        ../crates
        ../migrations
        ../api/openapi.json
        ../web/src/lib/licenses/third-party.json
      ];
    };
    strictDeps = true;
    nativeBuildInputs = [
      # the dependency list in the binaries, which nixpkgs' Rust builds embed and crane does not
      (buildPackages.cargo-auditable-cargo-wrapper.override {inherit (craneLib) cargo;})
      pkg-config
      cmake
      perl
    ];
    # crane leaves out nixpkgs' cargo setup hook: its frame pointers are set here, and its switches
    # that would link aws-lc and SQLite from the system stay out
    env.RUSTFLAGS = "-Cforce-frame-pointers=yes";
    # a dependency's file is named from its crate, such as `tokio-1.48.0/src/lib.rs`, in panic
    # messages, without the vendored sources' store path
    preBuild = ''
      for dir in $(sed -n 's/^directory = "\(.*\)"$/\1/p' "$cargoVendorDir/config.toml"); do
        RUSTFLAGS="''${RUSTFLAGS:-} --remap-path-prefix=$dir="
      done
      export RUSTFLAGS
    '';
    # `just test` runs the test suite
    doCheck = false;
  };
in
  craneLib.buildPackage (
    args
    // {
      cargoArtifacts = craneLib.buildDepsOnly (
        args // {buildPhaseCargoCommand = "cargoWithProfile build ${cargoArgs}";}
      );
      cargoExtraArgs = cargoArgs;

      env =
        args.env
        // {
          WEBUI_DIR = web;
        }
        // lib.optionalAttrs (revision != null) {RESEEK_GIT_REVISION = revision;};

      nativeBuildInputs = args.nativeBuildInputs ++ [installShellFiles];

      postInstall = ''
        installShellCompletion --cmd reseek \
          --bash <($out/bin/reseek completions bash) \
          --zsh <($out/bin/reseek completions zsh) \
          --fish <($out/bin/reseek completions fish)
        $out/bin/reseek man > reseek.1
        installManPage reseek.1
        install -Dm644 web/src/lib/licenses/third-party.json \
          $out/share/doc/reseek/third-party-licenses.json
      '';

      passthru = {inherit web;};

      meta = {
        description = "A Soulseek client daemon with a web UI, and its relay agent";
        license = lib.licenses.agpl3Only;
        mainProgram = "reseek";
        platforms = lib.platforms.linux ++ lib.platforms.darwin;
      };
    }
  )
