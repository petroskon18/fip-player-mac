# fiπ

A small native macOS player for [FIP](https://www.radiofrance.fr/fip) and all of its webradios, written in Rust.

![fiπ playing FIP Cultes, with the station grid below](docs/screenshot.jpg)

**Stations:** FIP, Cultes, Rock, Jazz, Groove, World, New, Reggae, Electro, Metal, Pop, Hip-Hop, French Songs (Sacré français !).

## Features

- Live now-playing info: cover, title, artist, album, label, genre, song progress and what's up next
- Thumbnail grid of every station showing what's playing on it right now
- Hi-fi AAC streams (192 kbps), falling back to 128 kbps MP3 automatically
- macOS Now Playing / Control Center integration and media keys
- **Menu bar mode**: hides the Dock icon and puts a π in the menu bar
  - click it for a mini player (cover, controls, volume)
  - right-click for a menu (play/pause, stations, open window, quit)
- Keyboard: <kbd>Space</kbd> play/pause · <kbd>←</kbd>/<kbd>→</kbd> change station · <kbd>↑</kbd>/<kbd>↓</kbd> volume
- Remembers your station, volume and menu bar mode

## Download

Grab `fipi-…-macos-universal.dmg` from the [latest release](https://github.com/petroskon18/fip-player-mac/releases/latest), open it and drag **fiπ** onto the **Applications** shortcut. It runs on Apple Silicon and Intel Macs (macOS 11+).

The app isn't notarized by Apple, so the first time macOS will say it can't be opened. Either right-click the app → **Open** → **Open**, or run:

```bash
xattr -dr com.apple.quarantine /Applications/fiπ.app
```

## Build

Requires a Rust toolchain (edition 2024) on macOS.

```bash
./bundle.sh                      # builds dist/fiπ.app and release/fipi-<version>-macos-universal.dmg
mv "dist/fiπ.app" /Applications/
```

Or just run it: `cargo run --release --bin fip_player`.

`fip_player --selftest` connects to every station's stream and metadata and prints the results.

## How it works

- **Metadata:** Radio France's public livemeta endpoint, `https://api.radiofrance.fr/livemeta/live/{stationId}/fip_extended`, polled every 30 s and at the end of each song.
- **Audio:** the Icecast stream is read over HTTP, decoded with [symphonia](https://github.com/pdeljanov/Symphonia) and played with [rodio](https://github.com/RustAudio/rodio).
- **UI:** [egui / eframe](https://github.com/emilk/egui); menu bar icon via [tray-icon](https://github.com/tauri-apps/tray-icon); media keys via [souvlaki](https://github.com/Sinono3/souvlaki).

| File | Purpose |
| --- | --- |
| `src/main.rs` | window UI, mini player, app state |
| `src/audio.rs` | stream → decoder → speakers |
| `src/meta.rs` | now-playing polling |
| `src/stations.rs` | station list and stream URLs |
| `src/menubar.rs` | menu bar icon, menu, Dock visibility |
| `tools/make_icon.rs` | draws the app icon |
| `bundle.sh` | builds the `.app` bundle |

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this project by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

The license covers this project's code only, not FIP/Radio France streams, metadata, cover art or names.

## Disclaimer

Unofficial personal project, not affiliated with or endorsed by Radio France or FIP. Streams, metadata and cover art belong to Radio France and their respective owners.
