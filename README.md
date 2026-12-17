<div align="center">

<img src="brand/vela-icon.png" alt="Vela Logo" width="128" height="128" />

# Vela

**Weightless Rust live video wallpaper engine & dashboard for Windows and macOS.**

[![Rust](https://img.shields.io/badge/Rust-2021-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Windows%20%7C%20macOS-Universal-0078D6?style=flat-square)](#install-from-github-releases)
[![Footprint](https://img.shields.io/badge/RAM-~15%20MB-22d3ee?style=flat-square)](#why-vela)
[![License: MIT](https://img.shields.io/badge/License-MIT-green?style=flat-square)](LICENSE)

*No embedded Chromium. No .NET runtime. No background bloat — just a single ~525 KB native Win32 binary.*

<br />

<img src="brag-output/brag.jpg" alt="Vela Showcase" width="760" />

</div>

---

## Why Vela?

Most live wallpaper apps embed an entire web browser (Chromium/WebView2) and .NET runtime just to loop an `.mp4` behind your icons, eating **150–300+ MB of RAM** even while you're working.

**Vela** attaches directly to Windows' native `WorkerW` desktop layer and streams hardware-decoded frames via `ffmpeg` into a `WM_PAINT`-clipped Win32 surface — dropping CPU to **0%** the instant you maximize a window or unplug your laptop.

| Metric | Browser-Based Engines | **Vela** |
| :--- | :--- | :--- |
| **Idle Tray RAM** | ~150–312 MB | **~15–20 MB** |
| **Binary Size** | 100+ MB | **~525 KB** |
| **Maximized Window** | Often keeps decoding | **Auto-Pauses (0% CPU)** |
| **Desktop Right-Click** | Native | **100% Pass-Through (`HTTRANSPARENT`)** |

---

## Install from GitHub Releases

Download the latest release from [**Releases**](https://github.com/reikuro404/vela/releases):

- **macOS (Apple Silicon & Intel)**:
  1. Install `ffmpeg`: `brew install ffmpeg`
  2. Download `Vela-macOS-Universal.dmg`, open it, and drag **Vela.app** into **Applications**.
  3. On first launch, right-click **Vela.app** → **Open** (or run `xattr -cr /Applications/Vela.app`).
- **Windows 10 / 11 (64-bit)**:
  1. Install `ffmpeg`: `winget install Gyan.FFmpeg`
  2. Download `Vela-Windows-x64.zip`, extract, and run `vela.exe`.

---

## Interactive Guide

<details>
<summary><b>1. Features & Smart Controls</b></summary>

- **Native Dark Studio GUI** (`Vela — Live Wallpaper Studio`):
  - **Choose Video / Image**: Native picker for `.mp4`, `.mkv`, `.webm`, `.mov`, `.avi`, `.gif`, `.webp`, `.png`, `.jpg`.
  - **Folder Playlist & Auto-Rotate**: Click **Next** or set auto-rotation (`OFF / 5m / 15m / 30m`) across all media in your wallpaper folder.
  - **Playback Tuning**: Switch **FPS** (`15 / 24 / 30`), **Scaling** (`Fill / Fit / Stretch / Center`), **Dim** (`0% / 20% / 40%`), and **Speed** (`1.0x / 0.5x`).
  - **Hardware Decoding**: Uses `-hwaccel d3d11va` with automatic software fallback.
- **Smart Auto-Pause**:
  - **Maximized / Fullscreen Windows**: Stops `ffmpeg` immediately when you're working in a maximized app.
  - **Battery Saver**: Automatically pauses on battery (`GetSystemPowerStatus`) and resumes on AC power.
  - **App Blacklist**: Pauses automatically when heavy apps (e.g., `javaw.exe`, `cs2.exe`, `valorant.exe`) are running.
- **Single-Instance System Tray**:
  - Closing the Studio window (`X`) hides it to the tray; launching `vela.exe` again focuses the existing window without creating duplicate tray icons.

</details>

<details>
<summary><b>2. Architecture & How It Works</b></summary>

```text
src/
├── main.rs     # Single-instance check, tray & GUI message loop
├── config.rs   # Persistent settings in %APPDATA%\vela\config.txt
├── engine.rs   # WorkerW attach, WM_PAINT clipped render, D3D11VA ffmpeg pipe, auto-pause
└── gui.rs      # Owner-drawn dark Win32 Studio UI & System Tray menu
```

1. **Desktop Attachment**: Sends `0x052C (0xD, 0x1)` to `Progman` to locate the `WorkerW` layer behind `SHELLDLL_DefView`.
2. **Input Pass-Through**: `VelaWall` is created with `WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_DISABLED` and returns `HTTRANSPARENT` on `WM_NCHITTEST`.
3. **DWM-Clipped Rendering**: Frames are drawn exclusively inside `WM_PAINT` (`BeginPaint` / `SetDIBitsToDevice` / `EndPaint`) so desktop icons and the taskbar are never covered.

</details>

<details>
<summary><b>3. Quick Start & Build from Source</b></summary>

### Prerequisites
- Windows 10 or Windows 11 (64-bit)
- [Rust](https://rustup.rs/) (`cargo`)
- [`ffmpeg`](https://ffmpeg.org/) available in `PATH` (`winget install Gyan.FFmpeg`)

### Build & Run
```powershell
git clone https://github.com/reikuro404/vela.git
cd vela
cargo build --release
.\target\release\vela.exe
```

Or launch directly with a video file and FPS:
```powershell
vela.exe "C:\path\to\wallpaper.mp4" 24
```

</details>

<details>
<summary><b>4. Configuration (<code>%APPDATA%\vela\config.txt</code>)</b></summary>

Settings are saved automatically when changed in the UI, or you can edit `%APPDATA%\vela\config.txt` directly:

```ini
video_path=C:\Users\you\Pictures\Wallpapers\wavy-grass.mp4
fps=24
scale_mode=Fill
dim_pct=0
half_speed=false
auto_pause=true
battery_pause=true
rotate_mins=0
span_monitors=false
blacklist=javaw.exe,cs2.exe,valorant.exe
```

</details>

---

<div align="center">

Built with Rust · Licensed under [MIT](LICENSE)

</div>
