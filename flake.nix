{
  description = "dashtop – TUI Rust (ratatui)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    crane.url = "github:ipetkov/crane";
  };

  outputs =
    {
      self,
      nixpkgs,
      crane,
      ...
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f (import nixpkgs { inherit system; }));

      # Dashtop ne lie que du Rust : sysinfo lit /proc et udev, zbus parle D-Bus en pur Rust.
      build =
        pkgs:
        let
          craneLib = crane.mkLib pkgs;
          musl = pkgs.stdenv.hostPlatform.isMusl;
        in
        craneLib.buildPackage {
          pname = "dashtop";
          version = "0.1.0";
          # `cleanSource` (et pas le filtre de crane) : les fixtures de `tests/` sont lues par
          # `include_str!` dans les tests, que la phase de check exécute.
          src = nixpkgs.lib.cleanSource ./.;
          strictDeps = true;
          # Hash du vendoring des crates (content-addressed) : `nix hash path` sur le
          # `vendor-cargo-deps` construit. À recalculer quand `Cargo.lock` change.
          cargoHash = "sha256-TljbN5z77xuxsX5MFmgjENBv7oADv6MdRLUuL2krR1w=";
          nativeBuildInputs = [
            pkgs.pkg-config
            pkgs.cargo-nextest
          ];
          buildInputs = nixpkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
            pkgs.udev
            pkgs.libelf
          ];
          # muse = binaire **statique**, posable sur une Debian/Alpine vierge.
          env.RUSTFLAGS = if musl then "-C target-feature=+crt-static" else "";
          # Un target émulé (aarch64 sur un host x86_64) ne peut pas exécuter ses tests : la
          # phase de check n'a de sens que là où le binaire tourne.
          doCheck = pkgs.stdenv.buildPlatform.canExecute pkgs.stdenv.hostPlatform;
          cargoTestCommand = "cargo nextest run --all-features";
          meta = {
            description = "Dashboard TUI des services systemd et des containers Docker/Podman";
            license = nixpkgs.lib.licenses.mit;
            mainProgram = "dashtop";
          };
        };
    in
    {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = [
            pkgs.cargo
            pkgs.rustc
            pkgs.clippy
            pkgs.rustfmt
            pkgs.rust-analyzer
            pkgs.pkg-config
            pkgs.openssl
            pkgs.cmake
            pkgs.perl
            pkgs.patchelf
            pkgs.gcc
            pkgs.cargo-nextest
            pkgs.cargo-watch
            pkgs.cargo-machete
            pkgs.just
            pkgs.nixfmt
            # Deps des crates de monitoring système (udev pour l'énumération matérielle)
            pkgs.udev
            pkgs.libxkbcommon
            pkgs.linuxHeaders
          ]
          ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
            pkgs.libelf
          ];
        };
      });

      packages = forAllSystems (pkgs: {
        default = build pkgs;
        dashtop = build pkgs;
        # Cross-compilation nixpkgs (pas de cargo-zigbuild à installer) + crt-static :
        # `nix build .#packages.<system>.dashtop-musl`. `shortcut: chaque target se construit sur
        # son propre host` (les hooks de crane sont des dérivations *natives* du target) : la matrice
        # CI associe chaque attr à son runner. Sur un host x86_64, l'attr aarch64 est refusé
        # (« platform mismatch ») tant que qemu/binfmt n'est pas enregistré.
        dashtop-musl = build (
          import nixpkgs {
            localSystem = pkgs.stdenv.buildPlatform.config;
            crossSystem = {
              config = "${pkgs.stdenv.hostPlatform.parsed.cpu.name}-unknown-linux-musl";
            };
          }
        );
      });

      # La palette Stylix que le module NixOS écrit doit rester celle que les tests de la config
      # lisent, et rien ne doit être écrit quand Stylix est désactivé.
      checks = forAllSystems (
        pkgs:
        let
          stylix = import ./nix/stylix-eval.nix {
            inherit pkgs;
            lib = pkgs.lib;
            system = pkgs.stdenv.buildPlatform.system;
            module = ./nixos-module.nix;
          };
          fixtures = nixpkgs.lib.cleanSource ./.;
        in
        {
          stylix = pkgs.runCommand "dashtop-stylix-check" { } ''
            cmp ${stylix.theme} ${fixtures}/tests/fixtures/stylix.toml
            cmp ${stylix.vide} ${fixtures}/tests/fixtures/stylix-vide.toml
            # Le thème s'écrit aussi sans le service d'export : `stylix = true` suffit.
            cmp ${stylix.sansService} ${fixtures}/tests/fixtures/stylix.toml
            if [ -n "${stylix.rien or ""}" ]; then
              echo "config dashtop écrite alors que Stylix est désactivé"
              exit 1
            fi
            touch $out
          '';
        }
      );

      formatter = forAllSystems (pkgs: pkgs.nixfmt);

      nixosModules.default = import ./nixos-module.nix;
      nixosModules.dashtop = import ./nixos-module.nix;
    };
}
