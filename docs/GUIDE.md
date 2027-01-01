# User guide

Everything the app can do, in the order you are likely to need it. For a quick overview see the [README](../README.md).

Open **Wallpaper Creator.exe** and drop in a video or picture, or choose one on the start page. If FFmpeg is missing, **Install FFmpeg** downloads it with winget. Review the source details in **Video setup**, then select **Build wallpaper** when ready.

The app prepares an MP4 for Wallpaper Engine, makes a preview image, builds an editable Scene at the output resolution, and installs the settings kit. Each build gets a new project folder.

## Choose a look

The start page shows every look in the **presets** folder. Pick one, then drop a video. **Low motion** switches to the calmer version of each look, which turns off moving weather, petals, sparks and flashes.

A look tints your video and draws its accents on top. **Color strength over the video** sets how strong the tint is: 0 shows the plain video, 1 replaces it with the look's own background. Find it in **Edit wallpaper settings**, or later in Wallpaper Engine's property panel. VINTAGE recolors the video in warm tones instead of tinting it.

## Start from a picture

Drop a PNG, JPG, WebP, BMP or GIF. Choose **Slow zoom**, **Gentle drift**, **Zoom and drift** or **Still**, how strong the motion is and how long one loop lasts. The app makes a seamless clip from it, so weather, widgets, effects and mouse parallax all work on top. An animated GIF plays as a video.

**Upscale with AI first** doubles the size of a small picture, up to 4K. See [AI tools](#ai-tools).

## Keyboard shortcuts, themes and language

- **Ctrl+O** opens a video, **Ctrl+S** saves the settings page, **Ctrl+Z** and **Ctrl+Y** undo and redo in the visual editor.
- **Ctrl+Plus**, **Ctrl+Minus** and **Ctrl+0** change the size of the interface.
- The **Theme** menu has Midnight, Resonant, Aurora, Graphite and Daylight. Your choice is remembered.
- **Help** has the language choice. Most of the app is available in Arabic. Encoder terms, Workshop preparation, library recovery and most effect names stay in English, and the layout stays left to right.
- You can also drop videos or a project folder on the window, or on the app's icon. Several videos open **Batch**.

## Reuse the same creation settings

1. Drop a video into Wallpaper Creator. In **Video setup**, choose encoding, dimensions, trim, thumbnail, audio, folder, and whether to apply the result. Load a full kit or use **Edit wallpaper settings** to customize the scene.
2. Open **Presets**, enter a name and select **Save creation preset**. Use **Update creation preset** to revise an existing name. The selection is remembered in `creation-presets.json` beside the app.
3. Drop or choose another video. Review the loaded settings and select **Build wallpaper**. Each new video supplies its own project name. A custom on-screen title stays as you set it. Select **Manual setup** to stop automatically loading the saved choices.

Creation presets store the settings and link to the kit folder, output location and any custom thumbnail file. Keep those files available. The app checks each new clip and reports adjustments, such as a shorter trim, a missing audio track or an unavailable encoder. These adjustments only affect this video unless you update the creation preset.

## Update features on an existing wallpaper

Close the Wallpaper Engine editor for that project. In Creator, select **Open existing project** and choose its `project.json`. Expand **Feature updater**, choose the full kit you want to use, then select **Update project features**. Reload the wallpaper in Wallpaper Engine after it finishes.

This refreshes the selected project's kit layers, scripts, quote library, property definitions and assets. It retains compatible property values, unrelated layers, the preview, MP4 and Workshop metadata. Direct edits inside a managed layer or kit asset can be replaced. If an older build needs the new audio layer, Creator can extract audio from the prepared MP4 and remux the video texture without re-encoding the video.

Before replacing files, Creator stages the update and checks for conflicts. It keeps the replaced files in **Wallpaper Creator backups** beside the project folder. The status shows the individual backup path. To restore manually, close the editor and copy the backed-up files over the project with their relative paths intact. In `changed-files.txt`, entries marked false were newly added and have no prior file. Only update projects from kits you trust. Opening a project alone makes no changes.

## Send an update to existing Workshop subscribers

1. Close the project in Wallpaper Editor. In Creator, choose **Open existing project** and select the original published scene’s `project.json`. Run **Feature updater** first if you want to refresh its kit.
2. Open **Workshop Manager**. Use **View listing** to check the read-only Workshop ID against your Steam item. A missing or invalid ID blocks the update. A new build with the same title does not inherit the original link.
3. Edit the title, description, visibility and thumbnail. **Fit for Workshop** center-crops a copy and reduces its size. Review the result, especially for animated GIFs. **Save locally** stores changed listing details in the project and backs up the old `project.json` in **Wallpaper Creator backups** beside the project folder. It keeps the old preview. Notes are saved separately in `workshop-notes/<id>.txt` beside Creator.
4. With the saved project in Wallpaper Engine’s editor folder, check the listing confirmation and choose **Publish update…**. Creator rechecks the ID, metadata, scene and preview before opening Wallpaper Engine. Select the matching project in Wallpaper Editor. Compare its folder with the path shown in Creator.
5. If needed, choose **Workshop → Share Wallpaper on Workshop**. Review the target, rating, visibility, tags and preview. **Only confirm Publish update in Wallpaper Editor when ready.** If the button says **Publish**, close the dialog and check the original project. Use **Copy change notes** and **Steam change notes** to add your notes separately.

Creator tries to navigate the English editor and show its upload progress through Windows accessibility controls. If those controls are unavailable, follow the steps above and watch progress in the editor. **Stop monitoring** stops Creator’s helper and leaves any upload running. The monitor times out after 15 minutes. Creator never presses the final publish button or asks for Steam credentials.

Wallpaper Engine [requires uploads through its own editor](https://steamcommunity.com/app/431960/announcements/) and warns that external uploads can result in a ban. See its [publishing guide](https://docs.wallpaperengine.io/en/scene/first/publishing.html) for Workshop requirements.

## Reuse the full wallpaper kit

The app loads kit folders from **presets** next to **Wallpaper Creator.exe**. Each full kit preset folder contains its saved settings, property definitions, layers, and all the kit assets. The app installs the selected preset’s kit into the new Scene.

1. Open a wallpaper in Creator and select **Edit project settings**. For a new video, select **Edit wallpaper settings** during video setup.
2. Enter a name and select **Save full kit preset**. To revise its settings, load it, make the changes, and select **Update selected preset**.
3. Drop the next video and select the preset in **Video setup**. Select **Load preset**, then build. An existing project’s settings panel also lets you load matching settings into that project.

To move a preset to another computer, copy the **whole preset folder** into **presets**. You can also add a kit folder containing `settings.json`, `control-look.json`, and `assets` to build with that kit’s defaults. **Import preset** can package an older JSON preset or the settings in a `project.json` with the active kit. A preset can be used with any source video and keeps the source clip, encoding choices, and Workshop listing separate.

## Quote library for CONTROL Resonant 1

Load **CONTROL Resonant 1**, open **Edit wallpaper settings**, then expand **Quote library → Browse quotes and configure playback**. The library ships offline in the preset folder. You can also manage it from **Edit settings for the next video**.

- Enable **Show title**. Click the title for a quote or hold it to restore your own text. **Rotate quotes automatically** starts on a quote and advances every 5–3,600 seconds. The default is manual, with a 60-second interval if you enable rotation. Restoring your title resets the timer.
- Choose **Quote language**, **Quote collection**, and **Quote category**. Arabic is the preset default. English has the largest selection. **Bilingual** limits the selection to paired entries. Switching languages keeps the same quote if a translation exists, otherwise it picks another eligible quote. An empty selection shows your title.
- **Show quote author** adds a credit when available. Search by text or author to preview entries. Search does not filter playback. Each language shuffles without replacement until its selection is exhausted. Reloading the wallpaper or changing the collection or category starts a fresh shuffle.
- **Update library** downloads new English entries from [INNER ATLAS / Wikiquote](https://huggingface.co/datasets/Zaneoiji/inneratlas-wikiquote) and [Sagius](https://github.com/gmalmeida/philosopher-quotes) using Windows curl. Short entries are filtered, deduplicated and categorized by keywords. Categories and historical attributions can be imperfect. Some historical material includes dated or offensive language. The supplied Arabic translations are independent renderings. Updates do not automatically translate new entries.
- **Import JSON or TXT** adds entries to this kit immediately. Use UTF-8. TXT takes one quote per line or tab-separated English, Arabic, author and category fields. JSON takes an array of strings or objects, as below. Omit either language if unavailable. An exact English match can add a missing Arabic translation. Use up to 350 characters per language and 100 per author. The import limit is 12 MiB and the library limit is 30,000 entries.

```json
[
  {"en":"The garden remembers the rain.","ar":"تتذكر الحديقة المطر.","author":"Example","category":"nature"},
  {"text":"A good question makes room for a different answer.","category":"wisdom"}
]
```

Categories are `love`, `sadness`, `dark`, `nature`, `motivation`, `wisdom`, `philosophy` and `general`. Omit the category for automatic tagging.

**Every new build includes the entire library, including your imports.** Collection and language filters only control what is shown. Keep private text out of kits you plan to share. Use **Update selected preset** to save playback choices. Saved full kit copies include their own quote data. Existing wallpapers retain their original library until rebuilt. Keep `QUOTE-CREDITS.txt` with exports.

## Several videos, lyrics and depth

Build or open a project, then select **Videos, lyrics and depth** on the start page. Close the project in Wallpaper Editor first, and reload the wallpaper after saving.

- **Several videos** adds up to five videos or pictures that crossfade with the main one. **By time of day** starts each one at the time you set, such as 07:00 and 19:30. **In turn** changes after the number of minutes you choose. They play without sound and fill the size of the main video. Each one adds to the project's size and to the work your graphics card does.
- **Synced lyrics** takes `.lrc` files you have. When a player that Windows recognizes plays one of these songs, its lines appear on the wallpaper in time. Turn on media integration in Wallpaper Engine for this. The app never downloads lyrics. They usually belong to someone, so remove them before you publish. The Workshop check warns you about them.
- **Picture depth** finds which parts of the picture are near and moves them more than the far ones as you move the mouse. It suits still pictures. In a moving video the depth doesn't follow the motion. It needs the depth tool described under [AI tools](#ai-tools).

Feature updates keep these layers.

## Live weather

Select **Weather** at the top, find your city and select **Turn on live weather**. Rain, snow, wind, fog and lightning on your active wallpapers then follow the real weather. This works with wallpapers made by this app that have the weather settings.

A small helper stays in the notification area and checks every 15 minutes, also while the app is closed. Select its icon to update now or turn it off. **Start with Windows** brings it back after a restart. Turning it off puts your own weather settings back on the wallpapers shown at that moment.

## Animate with keyframes

Open **Visual editor** from the wallpaper settings and select the title, clock, date or flip clock. Move the playhead, set the position, opacity or scale, and add a key. **Hold**, **Linear** and **Ease in-out** set how the values change between keys. **Loop** repeats the animation.

Saving attaches the keyframes to the wallpaper, and the animation starts when the wallpaper loads. Deleting the keys and saving again brings back the normal widget. Batch builds don't carry keyframes over. **Export SceneScript** writes them as separate files for your own scenes, and **Export Web…** makes a standalone web clock.

## AI tools

Both tools are optional, run on your PC, and are downloaded once when you first ask for them. **Remove download** deletes them again.

- **Upscaling** (about 46 MB) doubles the size of small videos and pictures, up to 4K. Find it under **Video setup → Picture**, or when you drop a picture. **Fast** suits videos and art. **Detailed** suits photos and is much slower. It needs a graphics card with Vulkan. Your own file stays as it is.
- **Picture depth** (about 147 MB) is used by **Videos, lyrics and depth**.

## Video setup

- **Native video** copies the original compressed video into an MP4, preserving its resolution, frame timing and bit depth. It works with H.264, HEVC and AV1 footage with even dimensions, square pixels and no rotation. You can still change audio and thumbnails. Switching to Native bypasses picture adjustments and trim.
- **Encode & adjust** offers Automatic, H.264, H.265/HEVC and AV1. Automatic reuses a compatible H.264 MP4 when the video and audio settings use their defaults. Otherwise it encodes H.264. HEVC and AV1 support optional **10-bit output**. Check decoder support in Wallpaper Engine. Increasing bit depth alone does not create HDR.
- **Encoder device** offers software encoding and the NVIDIA NVENC, Intel Quick Sync, and AMD AMF encoders that successfully run a test encode for the selected codec. GPU mode accelerates encoding. Decoding and filters can still use the CPU.
- **Video** groups the codec, device, quality, resolution, timing and MP4 network optimization. Choose a quality shortcut from Compact through Best, or set CRF, CQ, ICQ or QP directly. Lower numbers usually produce larger files. Quality mode supports an optional peak bitrate and buffer on NVENC and software H.264 and HEVC. Variable bitrate and constant bitrate offer a size estimate for the MP4 when the duration and bitrates are known. Allow extra space for the scene, video texture, thumbnail and sound layer.
- **Encoder** lists the compatible profiles, tuning modes, keyframe options, frame reordering and B-frame controls. H.264 supports manual levels on CPU and NVENC, plus entropy coding where available. HEVC profile choices follow the bit depth selected under Video. AV1 uses Main. Network optimization moves the index to the start of newly packaged MP4s. Disable bypass under Automatic to force a new encode.
- **NVIDIA NVENC** provides P1–P7 speed presets, multipass, lookahead, adaptive scene cuts and B-frames, spatial AQ strength, temporal AQ, non-reference P-frames and more. Lookahead unlocks the adaptive frame controls. Weighted prediction disables B-frames. GPU and driver support for individual options can vary.
- **Color** converts the actual video to Rec. 709, sRGB, Rec. 601 NTSC or PAL, Display P3 or Rec. 2020 SDR using FFmpeg zscale. Tagged PQ and HLG sources use HDR-to-SDR tone mapping on explicit conversion. Leave the space on Same as source to avoid this conversion. Missing SDR information defaults to Rec. 709 during conversion. **Data levels** converts between limited and full range. Auto keeps the source range.
- **Color space tag** overrides the primaries and matrix. **Gamma tag** overrides the transfer characteristic. These metadata controls leave the pixel values alone. Keep both on Match output unless correcting metadata. The preview is for checking composition and adjustments, and does not simulate the target display's color management.
- **Dimensions and timing** lets you keep the native resolution and frame rate while applying filters. Use 1.5×, 2×, 3× or 4× for a scale relative to each dropped clip. Pick 720p, 1080p, 1440p, 4K or custom dimensions for a fixed output with fit, crop or stretch. Use even dimensions from 16 to 8192 pixels. Use **Swap width and height** for vertical output. **High precision scaling** enables accurate rounding and full chroma interpolation. Frame rate and trim times are independent.
- **Scaling filter** offers Lanczos for crisp edges, spline for smoother results, bicubic for general use, bilinear for speed, area for downscaling and nearest neighbor for pixel art. These filters use FFmpeg resampling. For AI upscaling see [AI tools](#ai-tools). A creation preset remembers the scaling choice. If a relative scale exceeds the size limit on a later drop, the app keeps native resolution and displays a notice.
- **Picture** offers Crisp, Clean and Animation starting points, contrast-adaptive sharpening, unsharp mask, denoising, debanding and deinterlacing. **Detail level** softens fine texture below zero and boosts local contrast above zero. Picture presets keep brightness, contrast and saturation from the Color section.
- **Compare details** shows a center crop at the selected time before compression. The left side uses bicubic scaling without picture enhancements. The right side uses your settings. Video-frame and GIF thumbnails include picture adjustments. Custom images stay independent.
- **Audio** lets you select a source track, mute audio, set AAC bitrate, sample rate and channel layout, or keep an original AAC track when building without trim.
- **Wallpaper** opens scene settings, kits and destination controls. The output panel keeps the thumbnail, project name, export summary and Build button together. Use **Presets** to save these choices for the next drop.
- **Thumbnail** shows a live preview before you build. Choose **Video frame** and drag the time slider, type a time in seconds, or use the arrow buttons to step by one source frame interval. Choose **Custom image** to browse for a PNG, JPEG, or WebP file. Both options save a JPEG up to 512 pixels on the longest side.
- **GIF from video** creates a looping thumbnail. Set the start time and source length (0.2–10 seconds, 3 seconds by default). Frame and GIF times start at the beginning of the trimmed clip. The selected segment ends at the trim boundary if less time remains.

### Advanced GIF maker

Choose **Small**, **Balanced**, or **Detailed** for a starting point. Balanced uses 256 pixels at 10 fps. Adjust playback direction, speed (0.5–2×), frame rate (5–30 fps), longest side (128–512 pixels), palette (16–256 colors), and dithering. **Crop to square** lets you move the crop across the long side of the picture. These adjustments only affect the GIF.

**Ping-pong** plays forward and back without repeating the endpoints. Each loop can contain 2–300 frames. If the loop is too long, shorten the segment, lower the frame rate, or increase the speed. Pause and scrub the rendered loop to check individual frames. The preview shows the dimensions, playback duration, and file size.

**Save GIF...** exports a separate copy of the rendered GIF. **Build wallpaper** includes the selected GIF as the project thumbnail automatically.

### Project options

- **Styled** starts with the saved appearance of the selected look.
- **Plain** installs the same controls with the optional features ready to turn on.
- **Preview** opens the generated scene in a separate Wallpaper Engine window.
- Tick the apply option to have Wallpaper Engine show the result on the display you pick when the build finishes. You can also use **Apply wallpaper** at the end.

The default save location is Wallpaper Engine’s **projects\myprojects** folder when the installation is found. Each editable wallpaper goes in its own folder directly under **myprojects**. Selecting a folder nested inside **myprojects** resets the save location to **myprojects** so the generated wallpaper can appear in the editor’s **Open Wallpaper** dialog. If that dialog was open before the build, reopen it to refresh the list.

Choose a separate export location with **Change folder**. Use **Add to editor** on a completed or previously opened export to copy it into **myprojects**. Both the exported copy and any existing editor project with the same name are preserved.

## Edit wallpaper settings

Open **Edit settings for the next video** before choosing a video to set up the next build. After a build, the same panel edits the finished project. **Open existing project** brings back a Scene previously created with this app.

**Simple** shows the settings people use most. Choose **All settings** for the rest. Search across all the controls or select a category. Number settings accept a slider or exact typed value, and color settings accept a color picker or hex value. Every kit setting is visible under **All settings**, including controls for effects that are currently disabled.

Under **Audio**, set **Volume (%)** from 0 to 100 and use **Mute** to silence playback while keeping your volume setting. The CONTROL Resonant 1 kit saves both settings with the preset. When you build, Creator makes a looping stereo FLAC sound layer from the selected track and keeps the video texture silent. The prepared MP4 retains its audio. This adds a sound file to the project. Videos without audio and builds using **Video setup → Audio → Mute** omit the sound layer and its controls.

Under **Scene effects**, the **Glitch**, **Vignette** and **Scanlines** checkboxes each enable an effect without changing its saved strength. Older projects get their initial checkbox states from their previous strengths during a feature update.

Enable **Glitch** for animated horizontal tearing and RGB separation around the edges. Try 0.45 to start. In Wallpaper Engine, enable **Advanced controls** with Glitch on to see its extra sliders.

- **Edge radius** sets where the effect reaches full strength. Lower it to bring tearing closer to the center, or set it to zero for the whole screen. **Feather** softens the transition.
- **Bursts per second** and **Active time (%)** set how often the effect appears and how much of each cycle it lasts. Use 100% for continuous distortion. **Changes per second** sets how fast the bands move.
- **Band height** and **Band density** control the size and coverage of the horizontal strips. **Shift** moves the strips sideways. **RGB split** separates red and blue from green.

### Additional kit features (off by default)

- **Wind & precipitation** controls shared wind for fog, dust, rain, and snow. Direction is in degrees, with 0° pointing right and 90° pointing up. Wind speed and each layer's influence range from 0 to 1. Zero influence uses that layer's original motion.
- **Rain streaks** exposes density, speed, angle, length, width, and tint. The angle is measured from vertical, with positive values falling to the right. **Snowflakes** uses two depths and scales its density with display area. The **Precipitation particle budget** limits the two effects to 120–480 particles in total.
- **Audio visualizer** (`resonant_visualizer_*`): Frequency-domain **Spectrum bars**, **Spectrum ring**, and **Spectrum thin line** modes with 16–128 resampled bins, sensitivity, smoothing, size, height, position, offset, opacity, and color. Reads live Wallpaper Engine audio buffers independently of the wallpaper's FLAC audio layer and mute switch. Modes are labeled **Spectrum** because Wallpaper Engine exposes frequency-domain FFT buffers rather than time-domain waveform samples.
- **Rain on glass** (`resonant_rain_glass_*`): Procedural sliding droplet and micro-bead refraction pass rendered before all widgets so clock/date/title text stays sharp. Driven by shader elapsed time so droplets continue moving when the video is paused. Zero refraction leaves the image untouched, and UV sampling is clamped to image edges.
- **Water ripples** (`resonant_water_*`): Masked ripple displacement pass rendered before all widgets, supporting **Periodic drops**, **Click ripples**, and **Periodic + click** modes with strength, radius, decay, interval, feather, and percentage mask bounds (`left`, `right`, `top`, `bottom`). Clicks outside the mask do not trigger ripples, and edge UVs are clamped.
- **Flip clock** (`resonant_flip_clock_*`): Split-digit flip clock sharing one time source with **Local clock** (respecting 12/24-hour mode, seconds, Arabic/Western numerals, and stopwatch state). Only changed digits animate, swapping at the midpoint, and long sleeps or clock jumps snap cleanly to the final digits without getting stuck halfway.
- **Hijri calendar** (`resonant_date_calendar_mode`, `resonant_hijri_day_offset`): Adds **Gregorian**, **Hijri (Tabular Civil)**, and **Dual (Gregorian + Hijri)** display modes to the date label, calendar heading, and month grid, with integer day correction (`-2` to `+2` days). Uses the **Tabular Civil Islamic (Kuwaiti)** algorithm (Friday epoch `JDN 1948440`, 30-year leap cycle) over Gregorian dates `1900-01-01` to `2199-12-31`. Dates outside that range fall back automatically to Gregorian labels. Internal calendar event keys always remain Gregorian (`YYYY-MM-DD`).
- **Cinematic LUTs** (`resonant_lut_*`): Imports validated 3D `.cube` LUTs (SDR sRGB / Rec.709, sizes `2–65`) into a lossless strip PNG texture (`lut_table.png`), with an intensity blend slider and a bundled `17×17×17` identity table. Use **Import .cube LUT** / **Reset to Identity LUT** in **Edit wallpaper settings** or the CLI (`--import-lut <dir> <file.cube>`, `--reset-lut <dir>`). Malformed or unsupported HDR/Log LUTs are rejected without replacing the previous valid table.
- **CRT display** (`resonant_crt_*`): Combines barrel curvature, rounded corners with strict border fill (no texture wrap), resolution-normalized scanlines, RGB phosphor pattern, and optional flicker (off by default and suppressed when **Reduced motion** is enabled).
- **Depth of field / tilt-shift** (`resonant_dof_*`): Renders before all widgets with **Focus spot (face/subject)**, **Tilt-shift band (rotatable)**, and **Depth plane focus** modes, adjustable center, angle, width, falloff, and bokeh blur radius.
- **Draggable widgets** (`resonant_widget_edit_mode`, `resonant_widget_drag_snap`): Enables explicit edit-mode dragging for the title, clock, and date with single-widget pointer capture, grid snapping, safe-bounds clamping, and cancel/restore support. Normal widget clicks (quotes, stopwatch, calendar) are paused while edit mode is active.
- **Quote auto-fitting** (`resonant_quote_autofit`, `resonant_quote_min_scale`, `resonant_quote_max_lines`, `resonant_quote_overflow`): Measures shaped Latin and Arabic lines inside the target rectangle, reserves dedicated vertical space for the author credit, shrinks down to the minimum scale, and handles overflow by **Continuation (…)** or **Word-boundary pages**.
- **Visual editor**: Click **Visual editor** inside **Edit wallpaper settings** to open the 3-pane layout with a **Layers** list (visibility, lock, dependency-checked reorder persisted to `scene.json`), an interactive canvas with zoom-accurate coordinate conversion (`Drag/resize`), a synchronized **Before / After / Split** video-frame scrubber (with stale-decode rejection and an approximate-preview label for runtime-only effects), and coalesced **Undo / Redo** with unsaved-change tracking.

**Reset to profile** fills in the currently selected Styled or Plain profile. **Save and preview** writes the edits to the project and opens a Wallpaper Engine preview. Close the project’s Wallpaper Engine editor before making changes here so it loads the saved settings the next time it opens.

### Clock and calendar widgets

The analog clock, circular clock, world clocks, Pomodoro, countdown, progress display, and calendar events start disabled. Each has an anchor and a scale from 25 to 200 percent. Digital transitions default to Instant and use the existing Reduced motion control. The circular clock follows the existing 12/24-hour setting. Its thickness and gap are percentages of the outer radius.

- Enter world clock rows as `Name | IANA zone | UTC±HH:MM`, separated by semicolons. The third field is optional. When Wallpaper Engine cannot resolve the named zone, the readout uses the supplied fixed offset and labels it **fixed**. Without an offset it shows **Time zone unavailable**.
- Pomodoro defaults to 25 minutes of work, a 5-minute short break, a 15-minute long break, and four work sessions per cycle. Click **Next** after completion to advance, then **Start** when ready. Pause, Resume, Skip, and Reset act on Pomodoro independently of the clock stopwatch.
- Enter countdown targets as `YYYY-MM-DD HH:MM` and choose `local`, an IANA zone, or a fixed `UTC±HH:MM` offset. A repeated local time uses its first occurrence. A skipped local time shows an unavailable target.
- Add events under **Local calendar events** in an existing project's settings. Enter `YYYY-MM-DD | Label | #RRGGBB` for a dated event and `MM-DD | Label | #RRGGBB` for an annual event. Separate entries with semicolons. February 29 recurrences appear only in leap years. Open the calendar from the date and click a day to see up to five entries and a count of the remainder. The grid shows colors for the first two events.
- Event rows stay in the local project's settings. Creator omits them from presets, new exports, and copies sent to the editor. Use a copy with empty event rows when sharing a project. Clear the event field to remove the rows from the local project.

## Help, updates and bug reports

Under **Help**:

- **Check for updates** asks GitHub for the newest version. **Check when the app starts** is off until you turn it on. The app never installs an update by itself.
- **Copy diagnostics** copies the app, Windows and FFmpeg versions, the working encoders and recent errors. File names can appear in it, so read it before you share it.
- **Open log folder** shows the log in `%LOCALAPPDATA%\Wallpaper Creator\logs`. It records errors and crashes, and stays on your PC.

## What goes online

Nothing goes online until you start or turn on one of these. None of them sends your files or anything about you. As with any website, the service sees your IP address.

| Feature | Contacts | Sends |
| --- | --- | --- |
| Install FFmpeg | winget | The package name |
| Update library (quotes) | Hugging Face, GitHub | Nothing |
| AI tools | GitHub, Hugging Face | Nothing. Each download is checked against a fixed SHA-256 hash |
| Live weather | Open-Meteo | The city name you search for, then coordinates rounded to about 1 km |
| Check for updates | GitHub | Nothing |

## Requirements

Windows and FFmpeg and ffprobe beside the executable or on PATH. Wallpaper Creator runs without .NET or Node.js. CPU encoding requires `libx264` for H.264, `libx265` for HEVC, or `libsvtav1` for AV1. Hardware encoding requires the corresponding FFmpeg encoder and a supported GPU and driver. Keep the **presets** folder next to **Wallpaper Creator.exe**. Its `shared` folder holds the Arabic fonts that every look uses, so keep that too.

Video preparation and project creation run locally. For Scene texture compatibility, the prepared MP4 must be smaller than 2 GB.

## Command line

`"Wallpaper Creator.exe" --help` lists every command. The most useful one builds a project without opening the window:

```
"Wallpaper Creator.exe" --build video.mp4 output-folder request.json presets/aurora
```

`request.json` is optional and can hold `profile` (`control` or `clean`), `video` (encoding options) and `settings` (wallpaper properties). Settings in the request win over the preset's values.

With a picture instead of a video, `picture` sets the motion: `{"picture": {"motion": "zoom", "strength": 8, "seconds": 20}}`. `motion` is `zoom`, `drift`, `both` or `still`.

More commands for finished projects:

```
"Wallpaper Creator.exe" --set-videos project.json 07:00 night.mp4 19:30
"Wallpaper Creator.exe" --set-lyrics project.json song.lrc
"Wallpaper Creator.exe" --set-depth project.json
"Wallpaper Creator.exe" --upscale small.mp4
```

In `--set-videos`, the first time belongs to the main video. Leave out the videos or lyrics to remove them, and add `off` to remove depth.
