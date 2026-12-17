# SPDX-License-Identifier: GPL-3.0-only
{
  description = "drawplus";
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-25.11";
    rust-overlay.url = "github:oxalica/rust-overlay";
    # Rust targets and CI tools shared by wimp's applications
    wimp = {
      url = "git+https://git.int.m11s.de/slaxor/wimp";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.rust-overlay.follows = "rust-overlay";
    };
  };
  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      wimp,
      ...
    }:
    let
      pkgs = import nixpkgs {
        system = "x86_64-linux";
        overlays = [ rust-overlay.overlays.default ];
      };
      rust = pkgs.rust-bin.stable.latest.default.override {
        extensions = [
          "rust-src"
          "rust-analyzer"
        ];
        targets = wimp.lib.rustTargets;
      };
      runtimeLibs = with pkgs; [
        wayland
        libxkbcommon
        xorg.libX11
        xorg.libXcursor
        xorg.libXi
        xorg.libXrandr
      ];
      runtimePath = pkgs.lib.makeLibraryPath runtimeLibs;
      cargoToml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
    in
    {
      packages.x86_64-linux.default = pkgs.rustPlatform.buildRustPackage {
        pname = "drawplus";
        version = cargoToml.workspace.package.version;
        src = ./.;
        env = wimp.lib.buildEnv self ./Cargo.lock cargoToml.workspace.package.version;
        cargoLock = {
          lockFile = ./Cargo.lock;
          outputHashes = builtins.fromJSON (builtins.readFile ./outputHashes.json);
        };
        nativeBuildInputs = [ pkgs.makeWrapper ];
        postFixup = ''
          patchelf --add-rpath ${runtimePath} $out/bin/drawplus
          wrapProgram $out/bin/drawplus --prefix PATH : ${pkgs.fontconfig.bin}/bin
        '';
        postInstall = ''
          install -Dm644 packaging/drawplus.desktop -t $out/share/applications
          install -Dm644 packaging/icon.svg "$out/share/icons/hicolor/scalable/apps/drawplus.svg"
          install -Dm644 packaging/drawplus.xml -t $out/share/mime/packages
        '';
      };
      devShells.x86_64-linux.default = pkgs.mkShell {
        packages = [
          rust
          pkgs.just
          pkgs.jq
          pkgs.cargo-nextest
          pkgs.fontconfig.bin
        ];
        LD_LIBRARY_PATH = runtimePath;
      };
      # What the CI runs in: cross builds, packages, images.
      devShells.x86_64-linux.ci = pkgs.mkShell {
        inputsFrom = [ self.devShells.x86_64-linux.default ];
        packages = wimp.lib.ciPackages pkgs;
      };
    };
}
