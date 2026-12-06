# YTDownloader RS

An experimental Rust port of [ytDownloader](https://github.com/aandrew-me/ytDownloader) built with `gpui`.

## Development & Build Commands

Run the app in debug mode:

```powershell
cargo run -p ytdownloader-app
```

Build debug or release binaries:

```powershell
cargo build -p ytdownloader-app
cargo build --release -p ytdownloader-app
```

Run tests, Clippy, and build verification:

```powershell
cargo test --workspace
cargo clippy --workspace -- -D warnings
cargo build -p ytdownloader-app
```

## Packaging (`cargo-packager`)

Install `cargo-packager`:

```powershell
cargo install cargo-packager --locked
```

Build default packages for the current OS (outputs to `dist/`):

```powershell
cargo packager --release
```

Build only the Windows setup `.exe` (NSIS):

```powershell
Remove-Item Env:NSISDIR -ErrorAction SilentlyContinue; cargo packager --release --formats nsis
```

> Clearing `NSISDIR` is only needed if another local NSIS installation (such as Scoop) sets `NSISDIR` globally and overrides `cargo-packager`'s bundled plugins.

Build specific formats on each target OS:

- **Windows**: `--formats nsis`, `--formats wix`
- **macOS**: `--formats app`, `--formats dmg`
- **Linux**: `--formats deb`, `--formats appimage`, `--formats pacman`