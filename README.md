<div align="center">

<img src="rust/assets/icon.png" width="88" alt="">

# Wallpaper Creator

**Turn any video into an editable Wallpaper Engine scene.**

Clocks, weather, music, quotes and color grading on top of your own footage, with every setting still adjustable afterwards.

[Download](../../releases/latest) · [User guide](docs/GUIDE.md) · [Changelog](CHANGELOG.md)

![The start page with the look gallery](docs/images/home.png)

</div>

## Why a scene and not just a video

Wallpaper Engine can play a video on its own. A scene can do more: it reacts to your mouse and music, shows the time, and has layers you can move, recolor or switch off. Building one by hand takes hours. Wallpaper Creator does it from a video in a few clicks and leaves you a normal project you can open in Wallpaper Editor.

## Looks

Twelve themed looks, each with a **low motion** version, plus the full CONTROL Resonant 1 kit with every effect. A look tints your video and draws its own accents over it. These pictures were captured in Wallpaper Engine.

![The twelve themed looks](docs/images/looks.jpg)

## What it does

- **Prepares the video.** Trim, crop, scale, change speed, stabilize, sharpen, denoise, convert color or HDR, and hit a target file size. Encodes H.264, HEVC and AV1 on the CPU, NVIDIA, Intel or AMD.
- **Makes clean loops.** Finds matching start and end points, blends the seam, or plays back and forth.
- **Adds live widgets.** Digital, analog, flip and world clocks, a calendar with Hijri dates, Pomodoro, countdowns, an audio visualizer, now playing, and a library of 19,700 quotes.
- **Adds atmosphere.** Rain, snow, fog, fireflies, embers, petals, lightning, water ripples, film grain, CRT, depth of field and `.cube` LUTs.
- **Lets you edit visually.** Drag widgets on the canvas, reorder layers, compare before and after, animate with keyframes, undo anything.
- **Handles many at once.** Batch queue with resolution variants, a project library, and exports sized for each display.
- **Keeps projects healthy.** Updates features in old projects with a backup first, relinks missing files, estimates GPU cost and suggests what to turn down.
- **Prepares Workshop updates.** Drafts the listing, thumbnail and change notes, and scans for private data. You always press Publish yourself in Wallpaper Editor.

<table>
<tr>
<td width="50%"><img src="docs/images/setup.png" alt="Video setup"><br><b>Video setup</b> with a live preview</td>
<td width="50%"><img src="docs/images/editor.png" alt="Visual editor"><br><b>Visual editor</b> for layers and widgets</td>
</tr>
<tr>
<td><img src="docs/images/settings.png" alt="Wallpaper settings"><br><b>Settings</b> for every effect, searchable</td>
<td><img src="docs/images/daylight.png" alt="Daylight theme"><br><b>Five themes</b>, including a light one</td>
</tr>
</table>

## Get started

You need 64-bit Windows 10 or 11, [Wallpaper Engine](https://store.steampowered.com/app/431960/Wallpaper_Engine/) and FFmpeg.

### One-command installation

This downloads v1.0.0, checks its SHA-256 hash and extracts it into `Wallpaper Creator-v1.0.0` in your home folder. It stops if that folder already exists.

**Windows PowerShell**

```powershell
& { $ErrorActionPreference="Stop"; $d="$HOME/Wallpaper Creator-v1.0.0"; $z=[IO.Path]::GetTempFileName(); try { curl.exe -fLsS "https://github.com/ShadowGrey000/wallpaper-creator/releases/download/v1.0.0/Wallpaper-Creator-v1.0.0-windows-x64.zip" -o $z; if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $z).Hash -ne "44ca221027b0793dec42dfb6e69b5962e1726a3f7d04317b008ff774786684fd") { throw "Download or checksum failed" }; New-Item -ItemType Directory -Path $d | Out-Null; tar.exe -xf $z -C $d; if ($LASTEXITCODE) { throw "Extraction failed" }; Invoke-Item -LiteralPath "$d/Wallpaper Creator" } finally { Remove-Item -LiteralPath $z } }
```

If FFmpeg is installed, continue with step 3 below. Otherwise, complete step 1 first.

### Manual installation and first launch

1. Install FFmpeg: `winget install Gyan.FFmpeg`. You can also put `ffmpeg.exe` and `ffprobe.exe` next to the app.
2. Download the zip from [Releases](../../releases/latest) and extract all of it. Keep the `presets` folder next to the app.
3. Open **Wallpaper Creator.exe**, pick a look and drop in a video.
4. Select **Build wallpaper**, then **Apply wallpaper**.

The app isn't code-signed, so Windows SmartScreen may ask you to confirm the first start.

Everything runs on your PC. The app only goes online when you ask it to update the quote library or open a link.

## Build from source

Install [Rust](https://rustup.rs) 1.88 or newer and FFmpeg, then:

```
cd rust
cargo run --release
```

`cargo test` runs the unit tests and opens every screen without a window. The scene scripts have their own tests in `rust/tests`, which need Node.js and a release build. `python rust/recipes/build.py <folder>` regenerates the twelve themed looks.

| Folder | Contents |
| --- | --- |
| `rust/src` | The app: interface, FFmpeg pipeline, scene builder |
| `rust/src/project` | Scripts that run inside Wallpaper Engine |
| `rust/recipes` | Shaders and generator for the themed looks |
| `presets` | The looks, ready to use |
| `docs` | User guide and pictures |

## Credits and license

Quotes come from Wikiquote contributors and Sagius under Creative Commons licenses, and the Arabic fonts use the SIL Open Font License. See [THIRD-PARTY.md](THIRD-PARTY.md).

Copyright © 2026 ShadowGrey000. All Rights Reserved. Free for personal, non-commercial use. See [LICENSE](LICENSE) for details.

This is an independent project. It isn't affiliated with Wallpaper Engine, Valve or Remedy Entertainment.
