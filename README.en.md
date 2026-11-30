<p align="center">
  <img src="assets/icon.png" width="76" alt="Pictorial" />
</p>

<h1 align="center">Pictorial</h1>

<p align="center">
  <b>Ultra-lightweight native Windows image &amp; video viewer with always-on-top pinning</b>
</p>

<p align="center">
  <a href="README.md">Русский</a> · <b>English</b>
</p>

<p align="center">
  <code>Version 0.2.0</code> · <code>Pure Rust + Win32 / DirectComposition</code> · <code>No WebView2 or Electron</code> · <code>~3 MB</code>
</p>

---

## Why Pictorial

**Pictorial** strips away window chrome, menus, and bloat so only your **image or video** stays on screen—floating effortlessly above your desktop.

It is built for everyday workflows where speed and focus matter:
- **Keep visual references in front of you** while drawing, 3D modeling, designing, or coding;
- **Pin screenshots, diagrams, or tutorial videos on top of any app**—clicks outside the media pass right through to the windows behind it;
- **Browse folders of photos and videos instantly** with near-zero startup latency and minimal memory usage;
- **Open multiple files side by side** inside a **single shared `Pictorial` process**, avoiding duplicate GPU/runtime overhead.

---

## Screenshots & How It Works

### Frameless Image Viewing

Media automatically opens fitted inside your active monitor (never wider or taller than the screen). A sleek dark control pill fades in when you hover and disappears automatically when you move away.

![Frameless image viewer with floating HUD](docs/screenshots/viewer-hud.png)

### Hardware-Accelerated Video Playback

Videos play via Windows Media Foundation with GPU acceleration. The floating bar gives you play/pause, scrubbing timeline, playback speed (`0.5x – 3x`), and volume control—with your preferred speed and volume saved automatically.

![Video playback controls and speed selector](docs/screenshots/video-controls.png)

### Always-On-Top Pinned Mode

Right-click any image or video and select **Pin on top** (*«Закрепить поверх окон»*). The window shrinks tightly around the media, hides the HUD, and stays above every other app while letting you work normally underneath.

![Pinned compact window above a code editor with context menu](docs/screenshots/pinned-mode.png)

---

## Key Features

- **Borderless, transparent overlay** — zero window frames, zero drop shadows, click-through outside the media and HUD.
- **Compact Always-On-Top pinning** — locks position, zoom, and hotkeys so you never bump a pinned reference by accident.
- **Smart Multi-Monitor Support**:
  - **Remembers your preferred monitor** across restarts and opens there automatically;
  - **Strictly bounded to monitor resolution** so neither the window nor opened media ever overflows your screen;
  - **Drag seamlessly across monitors** with crisp Per-Monitor DPI v2 scaling;
  - **Wallpaper Engine friendly** — keeps an 8 px guard inside monitor edges so animated wallpapers stay running.
- **Single-Process Multi-Window Architecture** — opening 2, 5, or 10 files spawns lightweight sub-windows grouped under one `Pictorial` process in Task Manager, sharing one D3D11 / Direct2D / DirectComposition / WIC pipeline.
- **Tuned for Single-File & Multi-File Efficiency**:
  - `0% CPU` when idle on a static image or paused video (all timers stop automatically);
  - No background preloading of neighboring files into RAM;
  - Automatically releases extra full-res bitmaps when pinned and trims DXGI buffers when windows close or minimize;
  - Media Foundation loads lazily—zero video runtime overhead when viewing images only.
- **Smooth Controls & Rich Formats** — cursor-anchored smooth zoom, pan, 90° rotation, natural folder sorting, live folder refresh on focus, Drag & Drop (single or multiple files), animated GIF & WebP, crisp SVG rendering, and automatic EXIF orientation.

---

## Supported Formats

| Kind | Formats |
| --- | --- |
| **Images** | `JPG`, `JPEG`, `PNG`, `GIF` (including animated), `BMP`, `WebP` (including animated), `AVIF`, `TIF`, `TIFF`, `SVG` |
| **Videos** | `MP4`, `M4V`, `WebM`, `MOV`, `MKV`, `AVI`, `WMV`, `MPG`, `MPEG`, `OGV`, `3GP`, `TS`, `M2TS` *(depends on installed Windows Media Foundation codecs)* |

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

### Option 1 — Windows Installer (Recommended)

1. Download and run `Pictorial_0.2.0_x64-setup.exe` from **Releases**.
2. Approve the UAC prompt—Pictorial installs to `C:\Program Files\Pictorial` and registers image & video file associations.
3. Upgrading over an older version (`0.1.x`) replaces it cleanly in place.

Uninstall anytime from **Windows Settings → Apps → Installed apps → Pictorial**, or by running `C:\Program Files\Pictorial\uninstall.exe`.

### Option 2 — Portable Executable

Download standalone `Pictorial.exe` from **Releases** and run it anywhere—no installation and no external runtime required.

---

## Building from Source

Only Windows 10/11 and [Rust](https://rustup.rs/) (`x86_64-pc-windows-msvc`) are required. No Node.js or WebView2 needed.

```powershell
# Run unit tests
cargo test

# Build optimized Pictorial.exe (~3 MB)
cargo build --release

# Launch the compiled app
.\target\release\Pictorial.exe
```

To build the NSIS installer (requires [NSIS](https://nsis.sourceforge.io/)):

```powershell
makensis installer\pictorial.nsi
```
