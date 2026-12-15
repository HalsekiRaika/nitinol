{
  description = "niti: schema lock for nitinol declarations, with the nightly it is built with";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    # Pinned Rust toolchains, for the nightly niti-driver links the compiler of.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, flake-utils, rust-overlay }:
    let
      # The nightly niti-driver links the compiler of. The date is the one in
      # rust-toolchain.toml; rustc-dev holds the compiler's own crates and
      # libraries.
      toolchainDate = "2026-10-30";

      # niti as a package of `pkgs`, which must carry rust-overlay.
      mkNiti = pkgs:
        let
          toolchain = pkgs.rust-bin.nightly.${toolchainDate}.minimal.override {
            extensions = [ "rustc-dev" "llvm-tools" "rust-src" ];
          };
          rustPlatform = pkgs.makeRustPlatform {
            cargo = toolchain;
            rustc = toolchain;
          };
        in
        rustPlatform.buildRustPackage {
          pname = "niti";
          version = (pkgs.lib.importTOML ./Cargo.toml).workspace.package.version;
          src = pkgs.lib.cleanSource ./.;
          cargoLock.lockFile = ./Cargo.lock;

          # The tests build fixture workspaces that depend on nitinol by path
          # and on crates.io, neither of which the sandbox has.
          doCheck = false;

          nativeBuildInputs = [ pkgs.makeWrapper ];

          # niti runs the `cargo` and `rustc` on PATH when no rustup toolchain
          # is named: make them the nightly, whatever the shell's PATH starts
          # with. niti-driver needs no wrapper: its build script links it with
          # the rpath of this toolchain's lib.
          postFixup = ''
            for program in niti cargo-niti; do
              wrapProgram "$out/bin/$program" --prefix PATH : "${toolchain}/bin"
            done
          '';

          meta = {
            description = "Schema lock for nitinol declarations";
            homepage = "https://github.com/HalsekiRaika/nitinol/tree/master/tools/niti";
            mainProgram = "niti";
            license = with pkgs.lib.licenses; [ mit asl20 ];
          };
        };
    in
    {
      # `pkgs.niti` for a nixpkgs that carries this overlay.
      overlays.default = final: prev: {
        niti = mkNiti (prev.extend rust-overlay.overlays.default);
      };
    } // flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };
        niti = mkNiti pkgs;
      in {
        packages = {
          default = niti;
          inherit niti;
        };
      }
    );
}
