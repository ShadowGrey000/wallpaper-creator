<div align="center">

<img src="rust/assets/icon.png" width="88" alt="">

# Wallpaper Creator

**Turn any video or picture into an editable Wallpaper Engine scene.**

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
- **Brings pictures to life.** Turns a picture into a seamless clip with a slow zoom or drift, and adds weather, widgets and mouse parallax on top. Picture depth makes near parts move more than far ones.
- **Upscales with AI.** Doubles small videos and pictures, up to 4K, on your own graphics card.
- **Makes clean loops.** Finds matching start and end points, blends the seam, or plays back and forth.
- **Adds live widgets.** Digital, analog, flip and world clocks, a calendar with Hijri dates, Pomodoro, countdowns, an audio visualizer, now playing, and a library of 19,700 quotes.
- **Plays several videos.** Crossfades between up to six clips by time of day, such as a day and a night version, or in turn.
- **Shows synced lyrics.** Uses the `.lrc` files you have while the song plays.
- **Follows your weather.** Live rain, snow, wind, fog and lightning for a place you choose.
- **Adds atmosphere.** Rain, snow, fog, fireflies, embers, petals, lightning, water ripples, film grain, CRT, depth of field and `.cube` LUTs.
- **Lets you edit visually.** Drag widgets on the canvas, reorder layers, compare before and after, animate the title and clocks with keyframes, undo anything.
- **Handles many at once.** Batch queue with resolution variants, a project library, and exports sized for each display.
- **Keeps projects healthy.** Updates features in old projects with a backup first, relinks missing files, estimates GPU cost and suggests what to turn down.
- **Prepares Workshop updates.** Drafts the listing, thumbnail and change notes, and scans for private data. You always press Publish yourself in Wallpaper Editor.
- **Speaks Arabic.** Most of the interface is available in Arabic under **Help**.

<table>
<tr>
<td width="50%"><img src="docs/images/setup.png" alt="Video setup"><br><b>Video setup</b> with a live preview</td>
<td width="50%"><img src="docs/images/editor.png" alt="Visual editor"><br><b>Visual editor</b> for layers and widgets</td>
</tr>
<tr>
<td><img src="docs/images/settings.png" alt="Wallpaper settings"><br><b>Settings</b> for every effect, searchable</td>
<td><img src="docs/images/daylight.png" alt="Daylight theme"><br><b>Five themes</b>, including a light one</td>
</tr>
<tr>
<td><img src="docs/images/extras.png" alt="Screen with several videos, synced lyrics and picture depth"><br><b>Videos, lyrics and depth</b> for a finished project</td>
<td><img src="docs/images/arabic.png" alt="Wallpaper settings in Arabic"><br><b>Arabic interface</b> for most of the app</td>
</tr>
</table>

## Known issue

Some effects of the **CONTROL Resonant 1** kit don't show in Wallpaper Engine 2.9: the flip clock, water ripples, rain on glass, CRT, VHS, pixelation, LUTs and dynamic grading, depth of field, chromatic aberration, lens flare, letterbox, kaleidoscope, dream, selective mono, camera motion, the music bass effect, and the cursor flashlight and distortion. The twelve themed looks don't use them.

## Get started

You need 64-bit Windows 10 or 11, [Wallpaper Engine](https://store.steampowered.com/app/431960/Wallpaper_Engine/) and FFmpeg, which the app can install for you.

Paste this into PowerShell:

```powershell
irm https://raw.githubusercontent.com/ShadowGrey000/wallpaper-creator/main/install.ps1 | iex
```

It downloads the latest release, checks its SHA-256 hash, installs it in `%LOCALAPPDATA%\Programs\Wallpaper Creator` and adds a Start menu entry. If FFmpeg is missing, it offers to install it. Run it again to update. Your presets and settings are kept.

Then open **Wallpaper Creator** from the Start menu, pick a look and drop in a video. Select **Build wallpaper**, then **Apply wallpaper**.

**Without a command:**

1. Download the zip from [Releases](../../releases/latest) and extract all of it. Keep the `presets` folder next to the app.
2. Open **Wallpaper Creator.exe**. If FFmpeg is missing, select **Install FFmpeg**. You can also run `winget install Gyan.FFmpeg` or put `ffmpeg.exe` and `ffprobe.exe` next to the app.

**Uninstall** in PowerShell. This also turns off live weather and removes the AI tools. Your presets, settings and finished wallpapers stay:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/ShadowGrey000/wallpaper-creator/main/install.ps1))) -Uninstall
```

The app isn't code-signed, so Windows SmartScreen may ask you to confirm the first start.

Your videos, pictures and settings stay on your PC. The app only goes online for things you start or turn on: installing FFmpeg, updating the quote library, downloading an AI tool, live weather and checking for updates. The [guide](docs/GUIDE.md#what-goes-online) lists what each one sends.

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

Quotes come from Wikiquote contributors and Sagius under Creative Commons licenses, the Arabic fonts use the SIL Open Font License, and live weather comes from [Open-Meteo](https://open-meteo.com) (CC BY 4.0). See [THIRD-PARTY.md](THIRD-PARTY.md).

Copyright © 2026 ShadowGrey000. All Rights Reserved. Free for personal, non-commercial use. See [LICENSE](LICENSE) for details.

This is an independent project. It isn't affiliated with Wallpaper Engine, Valve or Remedy Entertainment.
