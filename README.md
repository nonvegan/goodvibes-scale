# Goodvibes Scale

A Windows app for the Rowenta type 1019 Bluetooth bathroom scale, without the vendor's phone app, an account
or the cloud. Step on the scale and the weigh-in is saved on your PC.

![The main window: a dial, body figures and a trend line](assets/screenshots/main.png)

- Weight, body fat, muscle mass, water, bone, resting energy and BMI, in % and kg
- A trend line through the daily ups and downs
- Several people. A weigh-in goes to the one it fits, and unclear ones wait in Unassigned
- Runs in the tray, with a notification and a chime when a weigh-in is saved
- CSV export

## Status

Early. The protocol was worked out from one scale, which advertises itself as `SEB-Scale`. Collecting weigh-ins
that the scale took while the app was closed is written from what similar scales do, and has not been confirmed
on this one. Other scales that speak the same
protocol may work, but none has been tried.

The body figures are estimates from published equations ([src/body.rs](src/body.rs) lists them). They will not
match the vendor's app exactly, and they are not medical advice.

## Install

Download `Scale-Setup-<version>.exe` from the
[latest release](https://github.com/nonvegan/goodvibes-scale/releases/latest) and run it. It needs 64-bit
Windows 10 or later and no administrator rights. It is not signed, so Windows may warn about it. To update, run a
newer one over it.

The scale does not need pairing. If it is listed in the Windows Bluetooth settings, remove it there.

## Your data

Everything stays in `%LOCALAPPDATA%\ScaleApp`, and the app never goes online:

- `readings.db`, an SQLite database with people and weigh-ins
- `scale-app.log`, the raw messages for debugging. It contains weights and your scale's address, so check it before
  you attach it to an issue

## Build

On Windows, `cargo build --release` gives the app without its icon. On Linux, `installer/build.sh` cross-compiles
the app and the installer into `dist`. It needs Rust with the `x86_64-pc-windows-gnu` target, `makensis`, and
`pip install ziglang cargo-zigbuild`.

`cargo run -- --demo` shows made-up data and works on Linux too, and so does `cargo test`.

To release, set the version in `Cargo.toml`, run `cargo check` so `Cargo.lock` follows, commit, then push a tag:
`git tag v1.2.3 && git push origin main v1.2.3`. CI tests it, builds the installer and publishes the release.

| File | What it does |
|---|---|
| `src/protocol.rs` | Decodes the scale's messages. See [docs/protocol.md](docs/protocol.md) |
| `src/ble.rs` | Windows Bluetooth: find, connect, retry |
| `src/link.rs` | Turns messages into saved weigh-ins and notifications |
| `src/db.rs` | People, weigh-ins, dropping repeats, automatic assignment |
| `src/body.rs`, `src/trend.rs` | Body estimates and the trend line |
| `src/app.rs`, `src/dial.rs` | The window |
| `src/tray.rs`, `src/notify.rs` | Tray icon, notification and chime |

## Credits

[openScale](https://github.com/oliexdev/openScale) and
[ble-scale-sync](https://github.com/KristianP26/ble-scale-sync) documented this family of scales. No code was
copied from them.

Not affiliated with Rowenta or Groupe SEB.

[MIT](LICENSE)
