# Changelog

## 1.1.0

### New
- Start from a picture. It becomes a seamless clip with a slow zoom or drift, and everything works on top of it.
- Keyframes now animate the wallpaper itself. Saving in the visual editor attaches them to the title, clock, date and flip clock.
- **Videos, lyrics and depth** adds up to five more videos that crossfade by time of day or in turn, synced lyrics from your `.lrc` files, and picture depth that follows the mouse.
- **Live weather** makes rain, snow, wind, fog and lightning follow the real weather in your city.
- AI upscaling for videos and pictures. The AI tools are optional downloads.
- **Install FFmpeg** button for when it is missing.
- **Help** menu with **Copy diagnostics**, the log folder and **Check for updates**. Errors and crashes are now logged on your PC.
- Arabic interface for most of the app.
- The wallpaper settings open with the ones people use most. **All settings** shows the rest.
- New commands: `--set-videos`, `--set-lyrics`, `--set-depth`, `--upscale` and `--stop-weather`.

### Changed
- All looks share one copy of the Arabic fonts in `presets/shared`, which makes the presets about 24 MB smaller.
- The installer restarts live weather after an update. Uninstalling turns it off and removes the AI tools.
- Removed unfinished experiments that the app never used.

### Fixed
- Arabic quotes in the quote browser and Arabic project titles are drawn joined and in the right order.

### Known issues
- Some effects of the **CONTROL Resonant 1** kit don't show in Wallpaper Engine 2.9: the flip clock, water ripples, rain on glass, CRT, VHS, pixelation, LUTs and dynamic grading, depth of field, chromatic aberration, lens flare, letterbox, kaleidoscope, dream, selective mono, camera motion, the music bass effect, and the cursor flashlight and distortion. This also affects 1.0.0. The twelve themed looks don't use them.
- Live weather, several videos, synced lyrics and picture depth are new. They pass the automated tests but haven't been tried in a running Wallpaper Engine yet. Try them on a copy of a project first, and report what you see.

## 1.0.0

First public release.

### New
- Start page with a gallery of looks, captured in Wallpaper Engine.
- Five interface themes, zoom, keyboard shortcuts and a build progress page.
- Looks now tint your video instead of covering it. **Color strength over the video** adjusts this in every look.
- Drop videos or a project folder on the window or on the app's icon.
- `--help` lists every command with its arguments.
- The app warns before closing with unsaved changes.

### Fixed
- Opening the settings page no longer changes values by itself.
- A failed kit installation cleans up after itself, so you can try again.
- **Smaller output** works together with an upscale setting.
- The suggested shorter trim accounts for playback speed and loop mode.
- Very large pictures no longer crash the preview.
- Saved creation presets drop a crop that doesn't fit the new video.
- Settings in a `--build` request win over the preset's values.
- Builds no longer freeze at "Encoding" with FFmpeg 9.1 and some mono sound.
- Duplicating a project opened through a link or short folder name keeps its files independent.
- The performance page no longer rereads the kit on every frame.
