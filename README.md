<img src="src/app/logo.svg" width="96" height="96" alt="LIMB cursor logo">

# LIMB

**L**ive **I**nterpolated **M**otion **B**lur for the mouse cursor on Windows 11.

LIMB runs silently in the system tray (no window), renders fading copies of your actual cursor behind fast movements, and automatically configures itself to start when you sign in.

## Features & Details

- **Platform:** Windows 11 (`x86_64`) only.
- **Lightweight:** Zero external crate dependencies (built purely with Rust `std` and Win32 APIs).
- **Native Appearance:** Preserves your current cursor shape, color, and size across multiple monitors and varying DPI scales.
- **Fast-Flick Hiding:** Temporarily hides the real hardware pointer during rapid flicks and restores it immediately when you slow down or stop (includes crash/kill recovery on next launch).
- **Shell UI Safe:** Automatically backs off over higher-privilege Windows shell interfaces (Start, Search, Notification Center, Quick Settings, Task View, and Task Manager) so your cursor never disappears or flickers.
- **Tray Icon:** Click the LIMB icon in the notification area and choose **Exit** to close it.

> **Known Limitation:** Because `limb.exe` is unsigned and does not inject into `explorer.exe`, Windows restricts it from drawing the blur trail *on top of* the Start Menu, Search, or other elevated system overlays. It stays above standard popups and the taskbar whenever Windows permits.

## Installation

### Prebuilt Binary
1. Download `limb.exe` from the [Releases](../../releases) page (optionally verify the hash against `SHA256SUMS.txt`).
2. Move `limb.exe` to a permanent folder.
3. Run it once.

### Build from Source
Requires Rust `1.100+`:

```
cargo build --release
```
```
.\target\release\limb.exe
```

### Auto-Start Behavior
On launch, LIMB registers its executable path in the Windows Registry:
```text
HKCU\Software\Microsoft\Windows\CurrentVersion\Run\LIMB
```
*Note: If you move `limb.exe` to a different directory, run it once from the new location to update the startup path.*

## Stopping & Uninstalling

To stop LIMB, click its tray icon and choose **Exit** (or right-click → **Exit**). To also remove its startup entry, run the following in PowerShell:

```
Stop-Process -Name limb
```
```
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'LIMB'
```

*(Optional)* Remove the crash-recovery registry key for a complete cleanup:

```powershell
Remove-Item -Path 'HKCU:\Software\LIMB' -Recurse
```

## Configuration & Tuning

LIMB has no external config file or UI. To customize behavior, edit the constants at the top of `mod blur` in `src/main.rs` and rebuild:

| Constant | Default | Description |
| :--- | :--- | :--- |
| `TRAIL_OPACITY_PCT` | `50` | Opacity of the blur trail directly behind the pointer (`1`–`100`). |
| `DRAW_SPEED_CM` | `29` | Minimum cursor speed (in cm/s) required to trigger the blur (`0` = always active). |
| `TRAIL_MS` | `25.0` | Duration (in milliseconds) that the blur trail trails behind the cursor. |
| `HIDE_WHEN_FAST` | `true` | Swaps the real cursor for a blank one during rapid movements. |
| `HIDE_SPEED_CM` | `30` | Speed threshold (in cm/s) above which the real cursor is hidden. |

## Development

Run checks, linting, and tests locally:

```
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test
```

### Publishing a Release

Tagging and pushing a version triggers the automated release workflow:

```
git tag v0.1.0
git push origin v0.1.0
```

## Credits

The blur overlap math, cursor capture approach, and raw-input frame pacing are modeled after [sidlikesgrapess/CursorMotionBlur](https://github.com/sidlikesgrapess/CursorMotionBlur).

## License

Licensed under the [MIT License](LICENSE).
