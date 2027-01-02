<p align="center">
  <img src="assets/logo.svg" width="88" height="88" alt="">
</p>

<h1 align="center">Continuity</h1>

<p align="center">
  Clipboard, files, media, and one mouse and keyboard across macOS, Windows, Linux and Android —<br>
  directly over your own network. No cloud, no account.
</p>

<p align="center">
  <a href="https://github.com/hardope/continuity/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/hardope/continuity"></a>
  <a href="https://github.com/hardope/continuity/actions/workflows/release.yml?query=event%3Apush"><img alt="Release build" src="https://github.com/hardope/continuity/actions/workflows/release.yml/badge.svg?event=push"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-blue"></a>
</p>

Continuity fills the gap Apple's own Continuity leaves at the edge of its ecosystem. Copy on one device and paste on another, send files, control what's playing on a computer from your phone, or take over a computer's keyboard, mouse and screen — between any mix of Macs, PCs, Linux machines and Android phones. Every paired device talks directly to every other one on the local network: nothing passes through a server, and there's no account to make.

## Screenshots

**macOS** — the Continuity window, and its Details panel before and after granting what remote control needs:

<p align="center">
  <img src="docs/screenshots/macos-settings.png" width="760" alt="The Continuity window on macOS: this Mac's page, with its paired computers and phone and their connection status in the sidebar">
</p>
<table>
  <tr>
    <td><img src="docs/screenshots/macos-permissions-needed.png" width="400" alt="The Details panel on macOS with Screen Recording and Accessibility not yet granted, each with a Grant… button, and where to find them in System Settings"></td>
    <td><img src="docs/screenshots/macos-permissions-granted.png" width="400" alt="The same panel with both permissions allowed"></td>
  </tr>
</table>

**Windows** and **Linux** — the same window in the system's own web view, styled for each:

<table>
  <tr>
    <td><img src="docs/screenshots/windows-settings.png" width="400" alt="The Continuity window on Windows: this PC's page, with a Mac, a MacBook Pro and a phone nearby, ready to pair"></td>
    <td><img src="docs/screenshots/linux-settings.png" width="400" alt="The Continuity window on Ubuntu: this computer's page, with two Macs and a phone connected"></td>
  </tr>
  <tr>
    <td align="center">Windows</td>
    <td align="center">Linux (Ubuntu)</td>
  </tr>
</table>
<p align="center">
  <img src="docs/screenshots/linux-about.png" width="560" alt="The Details panel on Linux: the version, how remote control and remote unlock work on Linux, and tips">
</p>

**Android** — your devices, and one device's page: its actions, and a player for whatever it's playing, all on one screen:

<p align="center">
  <img src="docs/screenshots/android-devices.jpg" width="280" alt="The Android app's device list: two Macs, one of them playing music with a pause button beside it, and a computer nearby to connect to">
  &nbsp;&nbsp;
  <img src="docs/screenshots/android-device-page.jpg" width="280" alt="A Mac's page in the Android app: Send files, Control and Lock, then the track playing on the Mac with seek, previous, pause, next and volume">
</p>

## What it does

- **Clipboard** — copy text on one device and paste it on any other; each copy goes to every connected device.
- **Files** — send from a device's page (in the Continuity window or on your phone), from the tray menu, from your file manager — right-click → Send to on Windows, a Send with Continuity entry in Files, Dolphin and Nemo on Linux, Open With → Continuity in Finder — or from any Android app's share sheet. Any size: big files get a connection of their own and pick up where they left off if it drops, and either device can cancel one. They arrive in `Downloads/Continuity` (`Download/Continuity` on Android), or a folder you choose, and a notification says so.
- **Media** — see what's playing on a computer and control it from your phone: play and pause, previous and next, seek, volume, with the artwork, title and artist.
- **Glide** — one mouse and keyboard for everything on your desk. Put each computer or Android phone where it sits on the Glide page, then push the mouse past that edge of your screen: it carries on over there, and so does your typing. Press Control twice to bring it back. Placing one computer places you on the other, too, and each asks before it lets the other in.
- **See its screen** — see and control another computer's screen from your phone or from another computer. The computer asks you first, unless you've told it to trust that device.
- **Notifications** — see your Android phone's notifications on the computers you choose, from the apps you choose, and dismiss them from there.
- **Lock and unlock** — lock any of your computers from your phone. A Linux computer can be unlocked too, once you've allowed that phone to.
- **The Continuity window** — tray menu → **Open Continuity** on every desktop (on Windows, clicking the tray icon too): paired and nearby devices, pairing, sending files (drop them on a device, too) and the transfers under way, where received files go, placing devices for Glide, opening another computer's screen, what each device is allowed to do, pausing sync, and **Settings → Details** with what Continuity has done since it started and what Glide and screen control need on that computer.
- **Private by design** — devices find each other with mDNS and talk directly over TLS 1.3 with mutual authentication. Pairing is trust-on-first-use, confirmed by comparing a 6-digit code on both screens — the same trust model as SSH host keys.

## Download

Get the file for each device from the [latest release](https://github.com/hardope/continuity/releases/latest):

| | Install | Needs |
|---|---|---|
| **macOS** | Open `continuity-macos.dmg` and drag Continuity to Applications. | macOS 11 or later, Apple silicon or Intel. The Continuity window needs macOS 12. |
| **Windows** | Run `continuity-windows-setup.exe`: it adds a Start menu entry, starts Continuity at sign-in, and uninstalls cleanly. | Windows 10 or 11, 64-bit. On Windows 10 the Continuity window needs the [WebView2 Runtime](https://go.microsoft.com/fwlink/p/?LinkId=2124703) (Windows 11 has it). |
| **Linux** | `sudo apt install ./continuity-linux.deb`, which also installs the libraries it needs, then run `continuityd`. | Ubuntu 24.04 or Debian 13 or later, x86-64. |
| **Android** | Open `continuity-android.apk` on the phone, allowing installs from unknown sources. | Android 8 or later. |

Nothing is signed with a paid certificate yet, so expect one warning the first time. On **macOS** the app is ad-hoc signed but not notarized: right-click Continuity → **Open** (on macOS 15 and later: System Settings → Privacy & Security → **Open Anyway**). On **Windows**, SmartScreen: **More info** → **Run anyway**. If Windows Security later removes Continuity (it can mistake an unsigned app that watches the keyboard, as Glide must, for a keylogger), open Windows Security → **Protection history**, pick the Continuity entry, choose **Actions** → **Allow on device**, then run the installer again. The first time it starts on a Mac, macOS asks whether Continuity may send notifications: **Allow** is under the prompt's **Options** button.

Continuity lives in the menu bar or system tray, and its window opens from there. Windows 11 often hides a new tray icon behind the **^** overflow — drag it onto the taskbar to keep it in view. On GNOME the tray icon needs AppIndicator support: Ubuntu has it built in; elsewhere, install the AppIndicator extension.

## Getting started

1. Install Continuity on each device and put them on the same network.
2. On a computer, the Continuity window opens the first time it starts (later: tray icon → **Open Continuity**); on the phone, open the app.
3. Pick the other device under **Nearby** and pair. Both screens show a 6-digit code — confirm on each only if they match. Pairing is always a deliberate step: nothing pairs on its own.
4. From then on, paired devices reconnect by themselves. Copy something to try the clipboard, or open a device's page to send files, control its music, lock it or take over its screen.

## What Glide and screen control need

- **macOS** — two permissions: **Screen Recording** (otherwise another device sees only the wallpaper) and **Accessibility** (Glide, the keyboard and mouse, and your phone's play, pause and skip buttons). **Settings → Details** in the Continuity window shows whether each is on, with a **Grant…** button that asks for it and opens the right page of System Settings. macOS applies Screen Recording after Continuity restarts. On macOS 15 and later, also allow Local Network access when asked, or Continuity can't find your devices.
- **Windows** — nothing to set up. Windows doesn't let one app type into another running as administrator, or into a UAC prompt, so those stay view-only. If your devices can't find the PC, allow Continuity through Windows Defender Firewall on private networks.
- **Linux** — through the desktop's screen-sharing portal (GNOME and KDE, including Wayland). The first time, the desktop asks you to share the screen: choose it and allow it, and where the desktop supports it, it remembers. Gliding from a Linux computer to another device needs GNOME 45 or KDE Plasma 6.1 or later, on Wayland. Remote unlock works with GNOME's and KDE Plasma's lock screens (some standalone lockers, like swaylock, ignore it) and is off until you allow it for a device.
- **Android** — Glide is off until you turn it on under **Glide** on the app's home screen, where you also allow Continuity in Accessibility settings and choose which computers may use the phone.
- **Every computer** asks before it lets a device in. **Allow Glide** lets a computer's mouse and keyboard come here without ever seeing the screen; **See and control this computer without asking** covers the screen too. Both are on each device's page in the Continuity window.

## Status

0.1.7 is the current release, built and tested in CI on every platform's own runner.

- The Mac app is universal: it runs on Apple silicon (an M1) and on Intel (a Mac on macOS 12).
- Android only sends its clipboard while the app is open: Android 10 and later don't let apps read the clipboard in the background.
- The iOS app doesn't build yet — see [`docs/ios-build.md`](docs/ios-build.md).

The full write-up — protocol, security model and every bug worth remembering — is in [`docs/protocol.md`](docs/protocol.md).

## How it works

- **Discovery**: mDNS/DNS-SD (`_continuity._tcp`) on the local network.
- **Transport**: TLS 1.3, mutual certificate auth tied to each device's Ed25519 identity — no CA, no cloud.
- **Pairing**: trust-on-first-use with a 6-digit confirmation code shown on both devices; only trusted devices can connect at all.
- **Sync engine**: one shared Rust core (`continuity-daemon`) drives every app — the desktop tray app, the CLI, and (via UniFFI) the Android and iOS apps all sit on the same discovery, pairing and sync logic rather than reimplementing it per platform.
- **Remote control**: a separate, explicit consent step per session (not implied by pairing) starts keyboard and mouse relay over the existing connection, and a dedicated connection for the screen stream — kept apart on purpose, so a continuous frame stream can never delay a clipboard update or a keepalive ping.

## Building

**Desktop** (macOS, Windows, Linux), with stable Rust:

```bash
cargo build --release -p continuityd
```

On Linux, install the development packages first — the list is in [`.github/scripts/install-linux-deps.sh`](.github/scripts/install-linux-deps.sh). `cargo build -p continuityd --no-default-features` builds a "lite" desktop app with remote control compiled out entirely. `continuityctl`, a command-line tool for testing, isn't released; build it with `-p continuityctl`.

**macOS window** (needs Xcode): `apps/macos/ContinuitySettings/build-app.sh <output dir>`; CI puts it inside Continuity.app.

**Android**: see [`docs/android-build.md`](docs/android-build.md). **iOS**: see [`docs/ios-build.md`](docs/ios-build.md) — it doesn't build cleanly yet.

**Tests**: `cargo test --workspace --lib --bins` (unit tests), `cargo test -p continuity-daemon --tests` (two real engines over loopback mDNS), and `swift test` in `apps/macos/ContinuitySettings`.

CI ([`.github/workflows/release.yml`](.github/workflows/release.yml)) runs one lane per platform — its tests, then its build — on that platform's own runner for every `v*` tag, and publishes the release only when every lane passes. It can also be run by hand from [Actions](https://github.com/hardope/continuity/actions/workflows/release.yml), which builds the same files from `master` without making a release.

```
core/            Rust workspace — protocol, crypto, networking, the shared
                 sync engine, the desktop app (continuityd), the CLI
                 (continuityctl), and the mobile FFI layer (continuity-ffi)
apps/android/    Android app (Kotlin, Jetpack Compose)
apps/macos/      The macOS Continuity window (SwiftUI)
apps/ios/        iOS app (Swift, SwiftUI) + Share Extension
installers/      macOS app bundle, Windows installer, Linux desktop entry
assets/          Brand mark source (assets/logo.svg)
docs/            Protocol and security write-up, build notes, screenshots
```

## License

MIT — see [`LICENSE`](LICENSE).
