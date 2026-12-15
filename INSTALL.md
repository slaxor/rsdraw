# Installing drawplus

Every release on <https://git.int.m11s.de/slaxor/drawplus/releases> carries:

| System | File | Install with |
| --- | --- | --- |
| Debian, Ubuntu | `drawplus_<version>_amd64.deb` (or `arm64`) | `sudo apt install ./drawplus_<version>_amd64.deb` |
| Fedora, openSUSE | `drawplus-<version>-1.x86_64.rpm` (or `aarch64`) | `sudo dnf install ./drawplus-<version>-1.x86_64.rpm` |
| Arch | `drawplus-<version>-1-x86_64.pkg.tar.zst` (or `aarch64`) | `sudo pacman -U ./drawplus-<version>-1-x86_64.pkg.tar.zst` |
| Windows | `drawplus-<version>-windows-x64-setup.exe` | run it |
| anything else | `drawplus-v<version>-<target>.tar.gz` / `.zip` | unpack, run `drawplus` |

`SHA256SUMS` lists the checksums: `sha256sum --check --ignore-missing SHA256SUMS`.

The Windows installer is not signed, so SmartScreen asks once ("More
info", "Run anyway").

There is no ready-made macOS build. With Rust installed
(<https://rustup.rs>):

```sh
cargo install --locked --git https://git.int.m11s.de/slaxor/drawplus drawplus-gui
```

## Nix

Run it without installing:

```sh
nix run git+https://git.int.m11s.de/slaxor/drawplus
```

Install it into your profile:

```sh
nix profile install git+https://git.int.m11s.de/slaxor/drawplus
```

Or take it into a NixOS or Home Manager flake:

```nix
{
  inputs.drawplus.url = "git+https://git.int.m11s.de/slaxor/drawplus";

  # NixOS
  environment.systemPackages = [ inputs.drawplus.packages.x86_64-linux.default ];
  # Home Manager
  home.packages = [ inputs.drawplus.packages.x86_64-linux.default ];
}
```

## In the browser

<https://drawplus.m11s.de/> runs the version of the latest release.
Its files stay in the browser (local storage, a few MB) under
`/home`:

- **in:** the upload field above the window, or drop files on the page
- **out:** Save and Export also download the file
- **print:** the PDF opens in a new tab; print it from there at actual size

The browser keeps some keys for itself (Ctrl-W, Ctrl-T, Ctrl-N), and the
system's outline fonts are not available, so text uses the built-in font.

Build it locally with `just web` (in `nix develop`) and serve `target/web`
with any static web server, e.g. `python3 -m http.server --directory
target/web`.
