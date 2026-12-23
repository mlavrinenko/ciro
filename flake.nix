{
  description = "Ask one question with optional context from files and stdin.";

  inputs.mmz.url = "github:mlavrinenko/mmz/v0.17.0";
  inputs.nixpkgs.url = "https://flakehub.com/f/DeterminateSystems/nixpkgs-26.11-chilled/0.1.tar.gz";

  outputs =
    {
      self,
      mmz,
      nixpkgs,
    }:
    let
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      manifest = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package;
    in
    {
      packages = forAllSystems (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = manifest.name;
          inherit (manifest) version;
          src = pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions [
              ./Cargo.toml
              ./Cargo.lock
              ./src
              ./schemas
              ./config.yaml
              ./tests
              ./tools/openai-compatible-server-mock.rs
            ];
          };
          cargoLock.lockFile = ./Cargo.lock;
          nativeBuildInputs = [ pkgs.pkg-config ];
          buildInputs = [
            pkgs.aws-lc
            pkgs.zstd
          ];
          # The upstream client initializes its trust store even for loopback tests.
          nativeCheckInputs = [ pkgs.cacert ];
          __darwinAllowLocalNetworking = true;
          meta.mainProgram = manifest.name;
        };
      });

      apps = forAllSystems (pkgs: {
        default = {
          type = "app";
          meta.description = manifest.description;
          program = pkgs.lib.getExe self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        };
      });

      checks = forAllSystems (pkgs: {
        inherit (self.packages.${pkgs.stdenv.hostPlatform.system}) default;
      });

      devShells = forAllSystems (pkgs: {
        default = import ./nix/dev/shell.nix { inherit pkgs mmz; };
      });
    };
}
