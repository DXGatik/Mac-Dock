<div align="center">

<img src="assets/macdock_icon.png" alt="MacDock Logo" width="92">

# MacDock

### **macOS Tahoe Liquid Glass Experience for Windows 10 & 11**

Written from scratch in **Rust** on native **Win32 + tiny-skia + Direct3D 11**.  
No Windhawk. No Explorer patching. Fast, clean, and fully reversible.

<p>
  <a href="https://github.com/DXGatik/Mac-Dock/releases/latest">
    <img src="https://img.shields.io/badge/Release-V0.13-0A84FF?style=for-the-badge&logo=github&logoColor=white" alt="Release V0.13">
  </a>
  <img src="https://img.shields.io/badge/Windows-10%20%2F%2011-0078D4?style=for-the-badge&logo=windows11&logoColor=white" alt="Windows 10/11">
  <img src="https://img.shields.io/badge/Rust-stable%20GNU-CE422B?style=for-the-badge&logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Engine-Win32%20%2B%20tiny--skia-6E4FB8?style=for-the-badge" alt="Win32 + tiny-skia">
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-34C759?style=for-the-badge" alt="MIT License">
  </a>
</p>

<p>
  <b>By <a href="https://github.com/DXGatik">DXGatik</a></b> ·
  <a href="#-whats-new-in-v013">What's New</a> ·
  <a href="#-features">Features</a> ·
  <a href="#-install--build">Install & Build</a> ·
  <a href="#-safety--recovery">Recovery</a> ·
  <a href="#-developer">Developer</a>
</p>

<br>

<img src="docs/film.webp" alt="MacDock running on Windows 11: magnifying dock, GPU genie minimize, battery telemetry, and Control Center" width="100%">

<sub>Real screen capture on Windows 11 · Full video: <a href="docs/macdock.mp4">docs/macdock.mp4</a></sub>

</div>

---

## ✨ What's New in V0.13

- 🗑️ **Ray-Shaded Frosted-Glass Recycle Bin** — Matched `Empty` and `Full` Tahoe frosted-acrylic bins with molded glass walls, soft interior depth, diffused paper glow behind the front wall, clean paper cutouts, animated spring bounce, and fast `2.5 s` Recycle Bin polling.
- 🎨 **42 Curated macOS Tahoe Icons** — New high-resolution squircle icons for **Antigravity IDE**, **Gemini**, **GitHub Desktop**, **Discord**, and **Notepad**, alongside **This PC** and the full Tahoe library (`LIB_VERSION = 5`).
- ⚡ **1-Click App Icon Transformation** — Apply or undo any single app icon in one click, pick custom `.ico` / `.png` / `.jpg` / `.webp` icons, jump straight to `macosicons.com`, and revert everything safely via `--restore-icons`.
- 🎵 **Synchronized Dynamic Notch Music HUD** — True GSMTC anchor-timestamped playback tracking keeps elapsed time, remaining time, duration, and progress bars perfectly synced across both the Dynamic Notch and Control Center.
- 🛡️ **Hardened Security & Stability** — Fail-closed `.sha256` checksum verification, PE32+ x64 validation, atomic swap with rollback, HTTPS downgrade protection, atomic taskbar restoration (`taskbar_state.json`), and zero non-test panic-prone `.unwrap()` paths.
- 💻 **Low-Spec Tuned** — Built and profiled for **Intel Core i3-1115G4 · 8 GB RAM · Intel UHD Graphics** with idle timer sleep, tight dirty-rect updates, and performance presets.

---

## 📸 Before & After

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/before.jpg" alt="Stock Windows 11 desktop with default taskbar">
      <br><sub><b>Before</b> — Stock Windows 11 taskbar</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/after.jpg" alt="MacDock desktop with Liquid Glass dock, menu bar, and widgets">
      <br><sub><b>After</b> — MacDock menu bar, desktop widgets & Liquid Glass dock</sub>
    </td>
  </tr>
</table>

---

## 🚀 Features

<table>
  <tr>
    <td width="50%" valign="top">

### 🧊 Liquid Glass Dock
<img src="docs/dock-glass.jpg" alt="MacDock Liquid Glass dock">

- **10 Liquid Glass themes** with live behind-window capture and lens-bent edges
- Smooth cosine **magnification**, launch bounce, attention bounce & unread badges
- **Left / Bottom / Right** dock positions with auto-hide and optional full-screen edge reveal
- Multi-monitor bottom docks, drag-to-reorder, drag-to-pin, and drag-out removal
- **Accordion Downloads fan stack** with image thumbnails & `N More in Explorer`
- **Animated frosted-glass Trash** (drops recycle files immediately)
- Recent apps section, window fan or live window picker on hover, and optional per-window dots

    </td>
    <td width="50%" valign="top">

### 🌊 Direct3D 11 GPU Genie
<img src="docs/genie.png" alt="GPU Genie minimize animation">

- Snapshots minimizing windows at full resolution and renders a **128-row GPU mesh** (`Direct3D 11`, `4x MSAA`, mipmapped)
- Synchronized to DWM vblank for fluid high-refresh playback (60–144 Hz)
- Flows cleanly toward **bottom, left, or right** docks
- Cascading multi-window genie for Minimize All / Show All
- Saves minimized snapshots to disk so restores animate smoothly even after restarts
- Automatically restores Windows' native minimize animation on exit

    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">

### 🔋 Real Battery & Power Telemetry
<img src="docs/battery.png" alt="MacDock Battery flyout">

- Charge level, remaining time, wear, and cycle count
- Rejects bogus Windows sentinel battery rates (`i32::MAX` / `i32::MIN`)
- Real **CPU package power** via Windows Energy Meter (RAPL, no admin required)
- **NVIDIA GPU power** via NVML (leaves sleeping GPUs asleep)
- Learned system-rest draw for accurate estimates on AC power

    </td>
    <td width="50%" valign="top">

### 🎛️ Control Center & Menu Bar
<img src="docs/control-center.png" alt="MacDock Control Center flyout">

- Active app name with **File / Edit / View / Window / Help** shortcut menus
- **Dynamic Notch** with adaptive dual-color glass extracted from album artwork and synced playback controls
- Quick toggles for **Wi-Fi**, **Bluetooth**, **Dark Mode**, **Power Mode**, brightness, and volume
- Hosted system-tray (`^`) flyout, **Spotlight (`Alt+Space`)**, Apps launcher, and interactive **Calendar**
- Optional **seasonal snowfall** on dock & menu bar aligned with Performance presets

    </td>
  </tr>
</table>

### 🪟 More Built-In Highlights

| Feature | Details |
| --- | --- |
| **App Switcher (`Alt+Tab`)** | One icon per app, MRU order, quick-tap toggle, hover & click, `Q` quit / `H` minimize / `Esc` cancel |
| **27 Independent Desktop Widgets** | Native movable & resizable Liquid Glass widgets (clock, calendar, battery, CPU/RAM/disk, uptime, media, weather, and more) |
| **App Icon Transformation** | 42 curated Tahoe icons, duplicate-proof backups in `%APPDATA%\MacDock\icon_backups\`, 1-click `Apply` / `Undo` / `Pick…`, and `macosicons.com` link |
| **Animated Settings (21 Panes)** | Traffic-light floating window with search, smooth pane transitions, sliding sidebar pill, animated switches, and English / Indonesian / Simplified Chinese |
| **Productivity Utilities** | File Drop Zone, Local App Tracker, Workspace Memory, Hot Corners, Dynamic Wallpaper, Audio Mixer, Quick Look, and Mission Control helpers |
| **Smart Full-Screen Handling** | Automatically hides and sleeps during exclusive full-screen games (near-0% CPU), with optional overlay mode for borderless / F11 apps |

<p align="center">
  <img src="docs/switcher.jpg" alt="MacDock Alt+Tab switcher" width="49%">
  <img src="docs/widgets.jpg" alt="MacDock desktop widgets" width="49%">
</p>

---

## 📦 Install & Build

### Download Prebuilt Release

1. Open the [**Releases**](https://github.com/DXGatik/Mac-Dock/releases/latest) page.
2. Download both **`MacDock_V0.13.exe`** and **`MacDock_V0.13.exe.sha256`**.
3. Verify the checksum (optional, recommended):
   ```powershell
   Get-FileHash .\MacDock_V0.13.exe -Algorithm SHA256
   Get-Content .\MacDock_V0.13.exe.sha256
   ```
4. Run `MacDock_V0.13.exe` from any normal folder (e.g. `%LOCALAPPDATA%\Programs\MacDock`). No runtime or installer required.

### Build from Source (Windows)

Requires **Rust** with the **GNU** toolchain (no Visual Studio Build Tools needed):

```powershell
# 1. Install Rust from https://rustup.rs, then switch to GNU toolchain
rustup default stable-x86_64-pc-windows-gnu

# 2. Clone and build
git clone https://github.com/DXGatik/Mac-Dock.git
cd Mac-Dock
cargo fmt --all -- --check
cargo test --locked
cargo build --release --locked

# 3. Run
.\target\release\macdock.exe
```

### Cross-Compile from WSL2 (Ubuntu)

```bash
sudo apt update && sudo apt install -y gcc-mingw-w64-x86-64
rustup target add x86_64-pc-windows-gnu
cargo build --release --locked --target x86_64-pc-windows-gnu
```

Add the MinGW linker in `~/.cargo/config.toml`:
```toml
[target.x86_64-pc-windows-gnu]
linker = "x86_64-w64-mingw32-gcc"
```

---

## 🛡️ Safety & Recovery

MacDock never modifies Windows system files, application executables, or `HKLM` registry keys. Every change is local and safely reversible:

| Action | Command / Path |
| --- | --- |
| **Normal quit** | Menu bar Windows logo → **Quit MacDock** (restores taskbar automatically) |
| **Recover hidden taskbar** | `MacDock_V0.13.exe --restore` |
| **Restore original app icons** | `MacDock_V0.13.exe --restore-icons` (or **Settings → App Icons → Restore All**) |
| **Configuration file** | `%APPDATA%\MacDock\config.json` |
| **Icon backups** | `%APPDATA%\MacDock\icon_backups\manifest.json` |
| **Crash log** | `%APPDATA%\MacDock\panic.log` |
| **Clean uninstall** | Disable *Open MacDock at Login*, quit MacDock, restore icons if desired, then delete the `.exe` and `%APPDATA%\MacDock` |

---

## ⚙️ Key Configuration Options

All settings live in `%APPDATA%\MacDock\config.json` (auto-created on first launch) and can be edited from the **Settings** window:

| Key | Default | Description |
| --- | --- | --- |
| `IconSize` | `52` | Resting dock icon size in pixels |
| `DockPosition` | `"bottom"` | Dock edge: `"left"`, `"bottom"`, or `"right"` |
| `Magnify` | `1.75` | Hover magnification scale relative to resting size |
| `AutoHide` | `false` | Hide dock until pointer reaches its screen edge |
| `Genie` | `true` | Direct3D 11 GPU genie minimize / restore animation |
| `HideTaskbar` | `true` | Hide Windows taskbar while MacDock is running |
| `SecondaryDocks` | `true` | Show bottom dock across all connected monitors |
| `DownloadsStack` | `true` | Show accordion Downloads stack next to Trash |
| `AppSwitcher` | `true` | macOS-style `Alt+Tab` application switcher |
| `FullscreenReveal` | `false` | Reveal dock when pointer rests on edge over borderless / F11 apps |
| `MenuBarFullscreen` | `false` | Keep menu bar visible on a dark strip over borderless / F11 apps |
| `WindowPreview` | `"fan"` | Hover multi-window layout: `"fan"` or `"picker"` |
| `AutoTransformIcons` | `false` | Automatically apply Tahoe icons on startup |
| `UpdateCheck` | `true` | Check `DXGatik/Mac-Dock` GitHub Releases every 6 hours |

---

## 🔒 Privacy & Security

- **No telemetry, no accounts, no background uploads.**
- **Signed/Verified Self-Updater:** Checks only `api.github.com/repos/DXGatik/Mac-Dock/releases/latest`. Nothing downloads without your click. Every update **requires** a matching `.sha256` checksum, verifies the digest in constant time, validates the PE32+ x64 header, and performs an atomic swap with rollback on failure.
- **Weather Widget (optional):** Queries `open-meteo.com` only for the city you enter.
- **Usage Meter (optional, off by default):** Reads local logs only unless `ClaudeUsageOAuth` is explicitly enabled.

---

## ⚠️ Known Notes

- **Menu bar placement:** Lives on the primary monitor; bottom docks mirror across monitors when `SecondaryDocks` is enabled.
- **Tray flyout (`^`):** Only active while open to minimize shell conflicts with WinUI 3 apps.
- **GPU power reading:** Uses NVML on NVIDIA GPUs; non-NVIDIA systems display CPU + system-rest power cleanly.
- **Unsigned binary:** Release builds are standalone executables; verify using the published `.sha256` checksum.

---

<div align="center">

## 👨‍💻 Developer

<img src="assets/dxgatik_avatar.jpg" alt="DXGatik" width="96" style="border-radius:50%">

### **Gatik Sharma (`DXGatik`)**

*Student · Tech Enthusiast · Curious Builder exploring code, clean UI, and lightweight software tweaks.*

<p>
  <a href="https://github.com/DXGatik">
    <img src="https://img.shields.io/badge/GitHub-DXGatik-181717?style=for-the-badge&logo=github&logoColor=white" alt="GitHub DXGatik">
  </a>
  <a href="https://github.com/DXGatik/Mac-Dock">
    <img src="https://img.shields.io/badge/Repo-DXGatik%2FMac--Dock-0A84FF?style=for-the-badge&logo=git&logoColor=white" alt="Mac-Dock Repo">
  </a>
  <a href="https://github.com/DXGatik/Mac-Dock/releases">
    <img src="https://img.shields.io/badge/Releases-Download-34C759?style=for-the-badge&logo=windows11&logoColor=white" alt="Releases">
  </a>
</p>

---

<sub>
  <b>MacDock V0.13</b> · Built & maintained by <b><a href="https://github.com/DXGatik">DXGatik</a></b> · <a href="LICENSE">MIT License</a><br>
  macOS and the Dock are trademarks of Apple Inc. MacDock is an independent open-source project not affiliated with or endorsed by Apple.
</sub>

</div>
