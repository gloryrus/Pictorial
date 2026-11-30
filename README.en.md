<p align="center">
  <img src="assets/icon.png" width="76" alt="Pictorial" />
</p>

<h1 align="center">Pictorial</h1>

<p align="center">
  <b>Lightweight native Windows image &amp; video viewer with always-on-top pinning</b>
</p>

<p align="center">
  <a href="README.md">Русский</a> · <b>English</b>
</p>

<p align="center">
  <code>Version 0.2.0</code> · <code>Windows 10 / 11</code> · <code>Rust + Win32 / DirectComposition</code> · <code>~3 MB</code>
</p>

---

## Why Pictorial

**Pictorial** displays your image or video directly over your desktop with a fully transparent, borderless canvas and a minimal floating bar that appears only when you hover.

It is designed for everyday workflows where speed and clarity matter:
- **Keep visual references in front of you** while drawing, 3D modeling, designing, or coding;
- **Pin screenshots, diagrams, or tutorial videos on top of any app** — clicks outside the media pass straight through to the windows underneath;
- **Browse folders of photos and videos smoothly** with instant startup and cursor-anchored zoom;
- **Open multiple files side by side** — all windows share a single `Pictorial` process.

---

## Screenshots & How It Works

### Frameless Image Viewing

Images open fitted neatly inside your active monitor, never exceeding the screen resolution. The dark floating bar fades in on hover and hides itself automatically when you move away.

![Frameless image viewer with floating HUD](docs/screenshots/en/viewer-hud.png)

### Hardware-Accelerated Video Playback

Videos decode on the GPU via Windows Media Foundation. The floating bar provides play/pause, timeline scrubbing, playback speed (`0.5x – 3x`), and volume controls — your preferred speed and volume are saved automatically.

![Video playback controls and speed selector](docs/screenshots/en/video-controls.png)

### Always-On-Top Pinned Mode

Right-click any image or video and select **Pin on top**. The window shrinks tightly around the media, hides the HUD, and stays above every other app while you keep working normally underneath.

![Pinned compact window above a code editor with context menu](docs/screenshots/en/pinned-mode.png)

---

## Features

- **Borderless, transparent window** — full click-through outside the media and controls.
- **Compact Always-On-Top mode** — locks position, zoom, and shortcuts so you never move a pinned reference by accident.
- **Smart Multi-Monitor Support**:
  - **Remembers your preferred monitor** across restarts and opens there automatically;
  - **Strictly bounded to monitor resolution** so both the window and opened media always fit on screen;
  - **Drag smoothly across monitors** with crisp Per-Monitor DPI v2 scaling;
  - **8 px screen-edge guard** keeps animated wallpapers (such as Wallpaper Engine) running smoothly.
- **Single-Process Multi-Window Host** — multiple opened files run as lightweight windows inside one `Pictorial` process, sharing one D3D11 / Direct2D / DirectComposition / WIC pipeline.
- **Resource-Efficient Architecture**:
  - `0% CPU` while idle on a static image or paused video (timers stop automatically);
  - Loads files strictly on demand with bounded size metadata caching;
  - Initializes Windows Media Foundation lazily when playing video;
  - Releases extra full-resolution bitmaps when pinned and trims DXGI buffers when windows close or minimize.
- **Automatic UI Language Detection** — automatically uses English or Russian based on your Windows display language.
- **Smooth Controls & Wide Format Support** — cursor-anchored zoom, 90° rotation, natural folder sorting, automatic folder refresh on focus, single/multi-file Drag & Drop, animated GIF & WebP playback, crisp vector SVG rendering, and EXIF auto-orientation.

---

## Supported Formats

| Kind | Formats |
| --- | --- |
| **Images** | `JPG`, `JPEG`, `PNG`, `GIF` (including animated), `BMP`, `WebP` (including animated), `AVIF`, `TIF`, `TIFF`, `SVG` |
| **Videos** | `MP4`, `M4V`, `WebM`, `MOV`, `MKV`, `AVI`, `WMV`, `MPG`, `MPEG`, `OGV`, `3GP`, `TS`, `M2TS` *(uses system Windows Media Foundation codecs)* |

---

## Controls

| Action | Shortcut / Gesture |
| --- | --- |
| Open media | Click **Open image or video**, double-click associated files in Explorer, or Drag & Drop |
| Next / previous file in folder | Mouse wheel or `←` / `→` |
| First / last file | `Home` / `End` |
| Move media (including across monitors) | Left-click & drag |
| Smooth zoom toward cursor | `Ctrl` + mouse wheel, `+` or `−` |
| Reset zoom & rotation | `0` |
| Rotate 90° | `R` |
| Play / pause video | `Space` or HUD button |
| Pin / Unpin / Close window | Right-click |
| Dismiss menu / cancel drag | `Esc` |

---

## Installation

### Windows Installer

1. Download and run `Pictorial_0.2.0_x64-setup.exe` from **Releases**.
2. Approve the UAC prompt — Pictorial installs to `C:\Program Files\Pictorial` and registers image & video file associations.
3. If an earlier version is already installed, the installer upgrades it in place.

Uninstall anytime via **Windows Settings → Apps → Installed apps → Pictorial**, or by running `C:\Program Files\Pictorial\uninstall.exe`.

### Portable Executable

Download `Pictorial.exe` from **Releases** and run it directly from any folder as a single standalone binary.

---

## Building from Source

Requires Windows 10/11 and [Rust](https://rustup.rs/) (`x86_64-pc-windows-msvc`).

```powershell
# Run unit tests
cargo test

# Build Pictorial.exe (~3 MB)
cargo build --release

# Run
.\target\release\Pictorial.exe
```

To build the NSIS installer (with [NSIS](https://nsis.sourceforge.io/) installed):

```powershell
makensis installer\pictorial.nsi
```
