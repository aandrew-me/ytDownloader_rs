# ytDownloader (Rust)

An experimental Rust port of [ytDownloader](https://github.com/aandrew-me/ytDownloader) built with `gpui`.

## Development & Build Commands

Run the app in debug mode:

```powershell
cargo run -p ytdl-app
```

Build debug or release binaries:

```powershell
cargo build -p ytdl-app
cargo build --release -p ytdl-app
```

Run tests, Clippy, and build verification:

```powershell
cargo test --workspace
cargo clippy --workspace -- -D warnings
cargo build -p ytdl-app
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

## Publishing app updates

The app checks releases in `aandrew-me/ytdownloader_rs`. In-app installation supports Windows NSIS and writable Linux AppImages. On macOS, an update popup opens the matching GitHub release so users can install the DMG manually. Preferences links to the release for portable, DEB, and read-only installations.

1. Generate a release signing key with `cargo packager signer generate --path <private-key-path>`. Back up the private key securely. Set the GitHub Actions variable `YTDL_UPDATE_PUBLIC_KEY` to the contents of the generated `.pub` file and set `YTDL_UPDATE_PRIVATE_KEY` and `YTDL_UPDATE_PRIVATE_KEY_PASSWORD` as Actions secrets.
2. Bump the workspace version and run the release workflow. Use a SemVer prerelease suffix for Beta. Wait for the **sign-update** job before publishing the draft. It signs `updater.json`, which binds the release version, targets, and file hashes to the release key. Retain the same key for subsequent releases so installed builds can verify them.

The first updater-enabled Windows or Linux release must be installed manually. A build compiled without the public key can check for updates and open the release page.

To optionally sign and notarize the macOS DMG, set the `APPLE_SIGNING_IDENTITY` variable to the Developer ID Application identity. Set `APPLE_CERTIFICATE` to the base64-encoded P12 and configure `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD` (an app-specific password), and `APPLE_TEAM_ID` as Actions secrets.
