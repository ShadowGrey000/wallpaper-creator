## Install or update

Paste this into PowerShell on 64-bit Windows 10 or 11:

```powershell
irm https://raw.githubusercontent.com/ShadowGrey000/wallpaper-creator/main/install.ps1 | iex
```

It downloads the latest release, checks its SHA-256 hash, installs it in `%LOCALAPPDATA%\Programs\Wallpaper Creator` and adds a Start menu entry. You need Wallpaper Engine. If FFmpeg is missing, it offers to install it. Your presets and settings are kept.

**Without a command**
1. Download `Wallpaper-Creator-…-windows-x64.zip` below and extract all of it. Keep the `presets` folder next to the app.
2. Open **Wallpaper Creator.exe**. If FFmpeg is missing, select **Install FFmpeg**.
3. Pick a look and drop in a video or picture.

The app isn't code-signed, so SmartScreen may ask you to confirm the first start.

## Uninstall

This also turns off live weather and removes the AI tools. Your presets, settings and finished wallpapers stay.

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/ShadowGrey000/wallpaper-creator/main/install.ps1))) -Uninstall
```

The [guide](https://github.com/ShadowGrey000/wallpaper-creator/blob/main/docs/GUIDE.md) covers everything the app can do.
