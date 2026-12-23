# Changelog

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
