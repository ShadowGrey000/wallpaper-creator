"""Build the independent Guide 16 preset folders from public Creator modules."""
from copy import deepcopy
import json
from pathlib import Path
import shutil
import sys

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
SOURCE = ROOT / "presets/control-resonant-1"

def read(name):
    return json.loads((SOURCE / name).read_text(encoding="utf-8-sig"))

def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

def rgb(code):
    return " ".join(format(int(code[i:i + 2], 16) / 255, ".10g") for i in (0, 2, 4))

def script(code, default):
    return {"script": "'use strict';\n" + code + "\n", "value": default}

def update(expression, default):
    return script(f"export function update() {{ return {expression}; }}", default)

def bind(key, default):
    return {"user": "resonant_" + key, "value": default}

VIEW = script("""export function update() {
    const canvas = engine.canvasSize;
    const screen = engine.screenResolution;
    const fill = Math.max(screen.x / canvas.x, screen.y / canvas.y) || 1;
    const w = Math.min(canvas.x, screen.x / fill);
    const h = Math.min(canvas.y, screen.y / fill);
    const short = Math.min(w, h);
    return short > 0 ? new Vec4(w / canvas.x, h / canvas.y, w / short, h / short)
        : new Vec4(1, 1, 1, 1);
}""", "1 1 1 1")

BASS = script("""const audio = typeof engine.registerAudioBuffers === 'function'
    ? engine.registerAudioBuffers(engine.AUDIO_RESOLUTION_64 || 64) : null;
let level = 0;
export function update() {
    const props = engine.userProperties;
    if (!props.resonant_recipe_bass_enabled || props.resonant_reduced_motion) return level = 0;
    const bins = audio && audio.average;
    let total = 0;
    for (let i = 0; bins && i < 8; i++) total += Math.min(1, Math.max(0, Number(bins[i]) || 0));
    const cap = Math.max(0, Math.min(BASS_LIMIT, props.resonant_recipe_bass_cap));
    const target = cap * total / 8;
    const dt = Math.min(0.1, Math.max(0, engine.frametime || 0));
    level = target + (level - target) * Math.exp(-dt / (target > level ? 0.06 : 0.23));
    if (level < 0.0001) level = 0;
    return Math.min(cap, level);
}""", 0)

PROFILES = [
    ("RESONANT 2", "100F12 DB2838 F4F2EF", ["core", "clock-date", "quotes", "font-assets"],
        dict(show_title=True, title_position="left", title_size=37, title_font="sans", title_layout="fit",
             clock_position="topleft", clock_size=12, clock_offset_y=-215)),
    ("NOCTURNE", "101529 7468CF A5C9FF", ["core", "weather", "music"],
        dict(music_panel=True, music_progress=False, rain_enabled=True, rain_density=0.25,
             rain_width=0.85, rain_length=20, rain_speed=550)),
    ("NEON DRIVE", "180D38 FE47BA 49F0FF", ["core", "clock-date", "font-assets", "visualizer", "audio-analysis"],
        dict(clock_position="top", clock_size=12, clock_offset_y=-145, visualizer_enabled=True,
             visualizer_mode="bars", visualizer_bins=32, visualizer_height=52, visualizer_scale=0.95,
             visualizer_offset_y=0, visualizer_opacity=0.72)),
    ("ORBIT", "090D1A 437DFC EDF6FF", ["core", "clock-date", "font-assets", "visualizer", "audio-analysis", "weather"],
        dict(circular_clock_enabled=True, circular_clock_anchor="center", circular_clock_scale=125,
             circular_clock_thickness=5, visualizer_enabled=True, visualizer_mode="ring",
             visualizer_position="center", visualizer_bins=64, visualizer_height=54, visualizer_opacity=0.65,
             fireflies_enabled=True, fireflies_count=14, fireflies_radius=3, fireflies_glow=0.30)),
    ("AURORA", "0A2235 44DBB3 9673FF", ["core", "clock-date", "font-assets", "weather"],
        dict(clock_position="bottom", clock_size=13, clock_offset_y=70, fireflies_enabled=True,
             fireflies_count=20, fireflies_radius=3, fireflies_glow=0.31)),
    ("FROST", "E8F4FF 99D5F9 173451", ["core", "quotes", "font-assets", "weather"],
        dict(show_title=True, title_position="center", title_size=19, title_font="sans", title_offset_y=82,
             title_width=44, snow_enabled=True, snow_density=0.32)),
    ("EMBER", "180D0C E14425 FFAE51", ["core", "clock-date", "font-assets", "weather"],
        dict(clock_position="topright", clock_size=14, clock_offset_y=-115,
             embers_enabled=True, embers_rate=11, embers_lifetime=3.0, embers_zone=1,
             embers_zone_height=0.15, embers_trails=False)),
    ("SAKURA", "FFE1ED FFF9F4 66466D", ["core", "font-assets", "weather", "cinematic"],
        dict(foliage_enabled=True, foliage_type="petal",
             foliage_count=16, foliage_tint_override=True, dream_enabled=True, dream_intensity=0.12,
             dream_radius=4)),
    ("ZEN", "F3F0E7 927C63 45634B", ["core", "clock-date"],
        dict(pomodoro_enabled=True, pomodoro_work=25, pomodoro_short=5, pomodoro_anchor="center",
             pomodoro_scale=100)),
    ("TERMINAL", "07120A 71EE91 C4FFD3", ["core"], {}),
    ("VINTAGE", "38251A DA9154 F9DDA2", ["core", "cinematic"],
        dict(grain=True, grain_strength=0.14, vhs_enabled=False, vhs_intensity=0.22)),
    ("PURE", "101010 FAFAFA FAFAFA", ["core"], {}),
]


# How strongly each look tints the video by default. VINTAGE recolors it instead.
TINT = (0.55, 0.55, 0.60, 0.60, 0.55, 0.60, 0.50, 0.60, 0.70, 0.70, 1, 0.50)


def preview(root, recipe_id):
    """Copy the still captured from Wallpaper Engine."""
    relative = "previews/recipe.png"
    output = root / "assets" / relative
    output.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(HERE / "previews" / (recipe_id.removesuffix("-low-motion") + ".png"), output)
    return relative


def minimal_text(data, number, uniforms, prop):
    template = next(l for l in data["layers"] if l["id"] == 216)
    source = (HERE / "minimal-clock.js").read_text(encoding="utf-8")
    layers = []
    if number == 10:
        prop("terminal_digits", "Clock digits", "combo", "western",
             options=[dict(label="Western", value="western"), dict(label="Arabic", value="arabic")])
    if number == 12:
        prop("show_date", "Show date", "bool", False)
    parts = {10: [("Terminal clock", "20:08", 25), ("Terminal date", "2026-12-20", 10)],
             11: [("Vintage date stamp", "2026-12-20", 11)],
             12: [("Pure clock", "20:08", 13), ("Pure date", "2026-12-20", 8)]}[number]
    for i, (name, sample, size) in enumerate(parts):
        date = "date" in name.lower()
        code = f"const theme = {number};\nconst dateLine = {str(date).lower()};\n" + source
        layer = deepcopy(template)
        layer.update(id=1002 + i, name=name, text=script(code, sample), pointsize=size,
                     color=uniforms["accent" if number == 10 and not date else "light"],
                     visible=bind("show_date", False) if number == 12 and date else True,
                     horizontalalign={10: "left", 11: "right", 12: "center"}[number],
                     maxrows=1, limitwidth=False, limituseellipsis=False)
        if number == 11:
            layer.update(opaquebackground=True, backgroundcolor=uniforms["base"], padding="6 3")
        layers.append(layer)
    return layers


def build(output, number, low_motion):
    name, colors, modules, overrides = PROFILES[number - 1]
    name += " (Low Motion)" if low_motion else ""
    recipe_id = name.lower().replace(" (low motion)", "-low-motion").replace(" ", "-")
    root = output / recipe_id
    root.mkdir(parents=True, exist_ok=False)
    base, accent, light = map(rgb, colors.split())
    data = read("settings.json")
    source_modules = read("modules.json")["modules"]
    selected = [m for m in source_modules if m["id"] in modules]
    allowed = {
        "clock-date": {251, 252, 253, 254} if number == 9 else {44, 242} if number == 4 else {44},
        "quotes": {43, 359, 357, 358} if number == 8 else {43},
        "weather": {230},
        "music": {214, 215, 216, 229},
        "cinematic": {41, 341} if number == 11 else {329},
    }
    for module in selected:
        ident = module["id"]
        if ident in allowed:
            module["layers"] = [i for i in module["layers"] if i in allowed[ident]]
        if ident in ("weather", "clock-date", "quotes", "cinematic"):
            # Keep the public settings required by the retained scripts, but omit
            # properties for unused effects where their keys have distinct prefixes.
            drop = {"weather": ("rain_glass_", "lightning_", "wind_", "rays_", "thunder_"),
                    "clock-date": ("flip_clock_", "calendar_", "hijri_", "world_clock_", "pomodoro_", "countdown_", "progress_", "analog_clock_"),
                    "quotes": (), "cinematic": ()}[ident]
            if ident == "cinematic":
                prefixes = ("resonant_grain", "resonant_vhs_") if number == 11 else ("resonant_dream_",)
                stems = ("filmgrain", "/vhs") if number == 11 else ("dream_diffusion",)
                module["propertyKeys"] = [k for k in module["propertyKeys"] if k.startswith(prefixes)]
                module["assetPaths"] = [k for k in module["assetPaths"] if any(stem in k for stem in stems)]
            else:
                module["propertyKeys"] = [k for k in module["propertyKeys"]
                                          if not any(k.startswith("resonant_" + p) for p in drop)]
            if ident == "weather":
                module["assetPaths"] = [a for a in module["assetPaths"] if "/weather_" in a and "thunder" not in a]
            if ident == "clock-date":
                module["assetPaths"] = [a for a in module["assetPaths"] if any(x in a for x in ("clock_face", "clock_motion", "resonant_text"))]
                if number == 9:
                    module["assetPaths"] = []
                    module["propertyKeys"] = [k for k in data["properties"] if k.startswith("resonant_pomodoro_")]
            if ident == "quotes" and number != 8:
                module["assetPaths"] = [a for a in module["assetPaths"] if "quote_panel" not in a]
    # Fonts and shared text effects can belong to a separate module in newer source kits.
    # Preserve the portable files with their notices and use the same local resource paths.
    text_assets = [a for a in data["assets"] if a.startswith("fonts/") or "/resonant_text." in a or "/resonant_text/" in a]
    if number >= 9:
        text_assets = [a for a in text_assets if number == 10 and
                       a.rsplit("/", 1)[-1] in ("NotoSansArabic-Regular.ttf", "Noto-Arabic-OFL.txt")]
    already = {a for module in selected for a in module["assetPaths"]}
    text_assets = [a for a in text_assets if a not in already]
    font_module = next((m for m in selected if m["id"] == "font-assets"), None)
    if font_module is not None:
        font_module["assetPaths"].extend(text_assets)
    elif number <= 8 or text_assets:
        selected.append(dict(id="font-assets", name="Fonts and text resources", version=1,
                             minimumReaderVersion=1, required=True, dependencies=[], layers=[],
                             propertyKeys=[], assetPaths=text_assets, defaults={}))

    layer_ids = {i for m in selected for i in m["layers"]}
    layers = {l["id"]: l for l in data["layers"] if l["id"] in layer_ids}
    keys = {k for m in selected for k in m["propertyKeys"]}
    properties = {k: v for k, v in data["properties"].items() if k in keys}
    overrides = dict(overrides)
    overrides.update(audio_mute=True, audio_volume=0, show_date=False, show_quote_buttons=False,
                     title_click_quotes=False, clock_click_stopwatch=False, mouse_parallax=False,
                     bloom_enabled=False, stack_overlays=False, title_effect="none", clock_effect="none",
                     title_opacity=1, clock_opacity=1, clock_color=light, title_color=light,
                     visualizer_color=light if number == 3 else accent, weather_quality=0.5,
                     circular_clock_hour_color=light, circular_clock_minute_color=accent,
                     circular_clock_second_color=light, fireflies_tint=light, rain_tint=light,
                     embers_tint=light, foliage_tint=base, dream_tint=accent, quote_panel_color=accent,
                     quote_en_color=light, quote_ar_color=light)
    overrides["show_clock"] = number in (1, 3, 5, 7)
    if number >= 9:
        core = next(m for m in selected if m["id"] == "core")
        retained = {"resonant_reduced_motion", "resonant_widget_edit_mode"} if number == 9 else (
            {"resonant_reduced_motion"} if (number == 11 or low_motion) else set())
        core["propertyKeys"] = [k for k in core["propertyKeys"] if k in retained]
        properties = {k: v for k, v in properties.items()
                      if k in {key for m in selected for key in m["propertyKeys"]}}
    if number == 1:
        overrides.update(title_effect="outline", title_effect_strength=1.5,
                         title_effect_custom_color=True, title_effect_color=light)
    if low_motion:
        overrides.update(reduced_motion=True, visualizer_enabled=False, rain_enabled=False,
                         fireflies_enabled=False, snow_enabled=False, embers_enabled=False,
                         foliage_enabled=False)
        if number == 11:
            overrides["grain"] = False
    for k, v in overrides.items():
        key = "resonant_" + k
        if key in properties:
            properties[key]["value"] = v
    for module in selected:
        module["defaults"] = {k: properties[k]["value"] for k in module["propertyKeys"] if "value" in properties[k]}
        if "dynamicAssets" in module:
            module["dynamicAssets"] = [a for a in module["dynamicAssets"] if a in module["assetPaths"]]

    owned = []
    def prop(key, title, kind, value, **bounds):
        full = "resonant_" + key
        properties[full] = dict(text=title, type=kind, value=value, order=40+len(owned), **bounds)
        owned.append(full)
        return bind(key, value)

    blend = prop("recipe_art_mix", "Color strength over the video", "slider", TINT[number - 1],
                 min=0, max=1, step=0.05)
    uniforms = dict(artmix=blend, base=prop("recipe_base", "Base color", "color", base))
    if number != 12:
        uniforms.update(view=VIEW, accent=prop("recipe_accent", "Accent color", "color", accent))
    uniforms["light"] = prop("recipe_light", "Highlight color", "color", light)
    if number == 9:
        prop("zen_leaves", "Decorative leaves", "bool", not low_motion)
        uniforms["leaves"] = update(
            "engine.userProperties.resonant_zen_leaves && "
            "!(shared.resonantPomodoro && shared.resonantPomodoro.phase === 'work' && "
            "shared.resonantPomodoro.status !== 'ready') ? 1 : 0",
            0 if low_motion else 1)
    if number == 10:
        uniforms["scanlines"] = prop("terminal_scanlines", "Scanline opacity", "slider", 0.045,
                                    min=0, max=0.10, step=0.005)
    if number == 11:
        prop("vintage_scratches", "Occasional scratches", "bool", not low_motion)
        uniforms["scratch"] = script("""export function update() {
    const p = engine.userProperties;
    if (!p.resonant_vintage_scratches || p.resonant_reduced_motion) return new Vec4(0, 0, 0, 0);
    const t = Math.max(0, engine.runtime);
    const slot = Math.floor(t / 9);
    const position = ((slot * 37 + 13) % 97) / 97;
    const age = t - slot * 9 - (2 + (slot * 17 % 31) / 10);
    const opacity = age >= 0 && age < 0.28 ? 0.24 * Math.sin(Math.PI * age / 0.28) : 0;
    return new Vec4(position - 0.5, (position - 0.5) * 0.7, opacity, 0);
}""", "0 0 0 0")
    if number in (1, 7):
        cap = 0.20 if number == 1 else 0.12
        prop("recipe_bass_enabled", "Bass accent", "bool", not low_motion)
        prop("recipe_bass_cap", "Bass accent limit", "slider", cap, min=0, max=cap, step=0.01)
        uniforms["bass"] = dict(BASS, script=BASS["script"].replace("BASS_LIMIT", str(cap)))
    if number == 1:
        prop("recipe_glitch", "Edge glitch intensity", "slider", 0 if low_motion else 0.15, min=0, max=0.15, step=0.01)
        uniforms["glitch"] = update("engine.userProperties.resonant_reduced_motion ? 0 : engine.userProperties.resonant_recipe_glitch", 0)
        uniforms["phase"] = update("(engine.runtime % 10) / 10", 0)
    if number == 2:
        uniforms["fog"] = prop("recipe_fog", "Cool fog opacity", "slider", 0.15, min=0, max=0.35, step=0.01)
    if number == 5:
        prop("recipe_drift", "Aurora drift", "bool", not low_motion)
        uniforms["phase"] = update(
            "engine.userProperties.resonant_recipe_drift && !engine.userProperties.resonant_reduced_motion "
            "? (engine.runtime % 40) / 40 : 0", 0)

    art_assets = []
    def effect(tag, shader, uniforms, layer_id, label):
        stem = "guide16/" + tag
        frag, vert = (f"shaders/{stem}.{ext}" for ext in ("frag", "vert"))
        mat = f"materials/{stem}.json"
        definition = f"effects/{stem}/effect.json"
        art_assets.extend([frag, vert, mat, definition])
        (root / "assets" / frag).parent.mkdir(parents=True, exist_ok=True)
        (root / "assets" / frag).write_text(shader, encoding="utf-8")
        shutil.copyfile(SOURCE / "assets/shaders/resonant_kit/effects/music_bass.vert", root / "assets" / vert)
        write(root / "assets" / mat, dict(passes=[dict(shader=stem, blending="normal", cullmode="nocull",
                                                      depthtest="disabled", depthwrite="disabled")]))
        write(root / "assets" / definition, dict(version=1, replacementkey=f"guide16_{tag}", name=label,
                                                 group="colorize", passes=[dict(material=mat)], dependencies=[mat, vert, frag]))
        return dict(id=layer_id, name=label, image="models/util/fullscreenlayer.json", parallaxDepth="0 0",
                    visible=True, effects=[dict(id=layer_id+1, file=definition, passes=[dict(constantshadervalues=uniforms)])])

    shader = ((HERE / "pure.frag").read_text(encoding="utf-8") if number == 12 else
              f"#define THEME {number}\n" + (HERE / "art.frag").read_text(encoding="utf-8"))
    art = effect(recipe_id, shader, {k: uniforms[k] for k in ("base", "artmix")} if number == 12 else uniforms,
                 1000, "Recipe artwork")
    custom = [art]
    ordered = [art]
    if 230 in layers:
        ordered.append(layers.pop(230))
    if number == 6:
        weather = next(m for m in selected if m["id"] == "weather")
        for depth, density in (("near", 0.11), ("far", 0.21)):
            prop(f"recipe_{depth}_snow", f"Show {depth} snow", "bool", True,
                 condition="resonant_snow_enabled.value")
            prop(f"recipe_{depth}_density", f"{depth.title()} snow density", "slider", density,
                 min=0, max=0.5, step=0.01,
                 condition=f"resonant_snow_enabled.value && resonant_recipe_{depth}_snow.value")
            for key in (owned.pop(), owned.pop()):
                weather["propertyKeys"].append(key)
                weather["defaults"][key] = properties[key]["value"]
        keys = weather["propertyKeys"]
        keys.remove("resonant_snow_density")
        weather["defaults"].pop("resonant_snow_density")
        properties.pop("resonant_snow_density")
        blur = prop("recipe_panel_blur", "Panel blur", "slider", 1, min=0, max=1, step=0.1)
        panel = effect("frost-panel", (HERE / "frost-panel.frag").read_text(encoding="utf-8"),
                       dict(view=VIEW, tint=uniforms["base"], blur=blur), 1002, "Frost reading panel")
        ordered.append(panel)
        custom.append(panel)
    if number == 8:
        # Diffuse the artwork before the moving petals and the quote panel.
        ordered.insert(1, layers.pop(329))
    if number == 3:
        spectrum = layers[107]["alpha"]
        code = spectrum["script"]
        old = "viewBottom + viewH * 0.16"
        assert old in code
        code = code.replace(old, "viewBottom + viewH / 3")
        code = code.replace("const maxH = heightSetting * scaleSetting;",
                            "const maxH = Math.min(viewH * 0.12, heightSetting * scaleSetting);")
        spectrum["script"] = code
    if number == 2:
        fallback = "Even a familiar street\nlooks different after rain."
        prop("nocturne_quote", "Quiet quote", "textinput", fallback)
        card = deepcopy(layers[215])
        card.update(id=1002, name="Nocturne card", size="456 126", color=base, alpha="0.86")
        quote = deepcopy(layers[216])
        quote.update(id=1003, name="Nocturne quote", text=fallback, maxwidth="410", maxrows="2",
                     pointsize=8, limitwidth=False, limitrows=False, limituseellipsis=False, color=light)
        controller = dict(id=1004, name="Nocturne media controller", image="models/util/solidlayer.json",
                          alpha="0", size="1 1", origin="0 0 0",
                          visible=dict(script=(HERE / "nocturne.js").read_text(encoding="utf-8"), value=False))
        for index, pointsize in ((216, 9), (229, 7)):
            layers[index].update(maxrows=1, maxwidth=320, pointsize=pointsize, color=light)
        ordered.extend([card, quote, *layers.values(), controller])
        media = next(m for m in selected if m["id"] == "music")
        media["layers"].extend([card["id"], quote["id"], controller["id"]])
        key = owned.pop()
        media["propertyKeys"].append(key)
        media["defaults"][key] = fallback
        layers.clear()
    if number == 8:
        # Use the same native text layers and font files as the quote module.
        # This fixed paired layout has no dependency on playlist or reveal state.
        panel = deepcopy(next(l for l in data["layers"] if l["id"] == 215))
        panel.update(id=1002, name="Sakura quote panel", color=accent, visible=True, alpha="0.88",
                     size="600 380", origin=script("""export function update() {
    const c = engine.canvasSize;
    const d = engine.screenResolution;
    const fill = Math.max(d.x / c.x, d.y / c.y) || 1;
    const scale = Math.min(1, d.x / fill / 710, d.y / fill / 520);
    thisLayer.scale = new Vec3(scale, scale, 1);
    return new Vec3(c.x / 2, c.y / 2, 0);
}""", "1280 720 0"))
        custom.append(panel)
        ordered.append(panel)
        for i, lang, label, content, fonts, size, offset in (
            (1003, "en", "English", "Even after the branches are bare,\nthe garden remembers the faint color\nof spring. Give yourself the same patience\nwhile you wait for the next season.",
             [("Sans", "fonts/NotoSans-Regular.ttf"), ("Mono", "fonts/RobotoMono-Regular.ttf")], 11, 89),
            (1004, "ar", "Arabic", "حتى بعدما تتعرّى الأغصان،\nتتذكّر الحديقة لون الربيع الخافت.\nامنح نفسك القدر نفسه من الصبر\nوأنت تنتظر الفصل المقبل.",
             [("Tajawal", "fonts/resonant_kit/Tajawal-Regular.ttf"), ("Amiri", "fonts/resonant_kit/Amiri-Regular.ttf")], 13, -88),
        ):
            content_binding = prop(f"sakura_{lang}_text", f"{label} quote", "textinput", content)
            prop(f"sakura_{lang}_font", f"{label} typeface", "combo", fonts[0][1],
                 options=[dict(label=k, value=v) for k, v in fonts])
            prop(f"sakura_{lang}_size", f"{label} type size", "slider", size, min=7, max=18, step=1)
            position = script(f"""export function update() {{
    const c = engine.canvasSize;
    const d = engine.screenResolution;
    const fill = Math.max(d.x / c.x, d.y / c.y) || 1;
    const layout = Math.min(1, d.x / fill / 710, d.y / fill / 520);
    const font = engine.userProperties.resonant_sakura_{lang}_font;
    const size = engine.userProperties.resonant_sakura_{lang}_size;
    if (thisLayer.font !== font) thisLayer.font = font;
    if (thisLayer.pointsize !== size) thisLayer.pointsize = size;
    const bounds = thisLayer.size;
    const scale = Math.min(layout, 540 * layout / Math.max(1, bounds.x),
        150 * layout / Math.max(1, bounds.y));
    thisLayer.scale = new Vec3(scale, scale, 1);
    return new Vec3(c.x / 2, c.y / 2 + ({offset}) * layout, 0);
}}""", "1280 720 0")
            text = deepcopy(next(l for l in data["layers"] if l["id"] == 216))
            text.update(id=i, name=f"Sakura {label} quote", text=content_binding, font=fonts[0][1], color=light,
                        pointsize=size, origin=position, horizontalalign="center", verticalalign="center",
                        limitwidth=False, limitrows=False, limituseellipsis=False, visible=True)
            custom.append(text)
            ordered.append(text)
    if number == 9:
        readout = layers[251]
        clock_sources = HERE.parent / "src/project"
        shared_clock = (clock_sources / "clock_shared.js").read_text(encoding="utf-8")
        layout = shared_clock
        layout = layout.replace("Math.min(w / 2560, h / 1440)", "Math.min(w / 960, h / 540)")
        layout += (clock_sources / "clock_widget_layout.js").read_text(encoding="utf-8")
        timer = shared_clock + (clock_sources / "clock_pomodoro.js").read_text(encoding="utf-8")
        timer += (HERE / "zen-timer.js").read_text(encoding="utf-8")
        styles = zip(layers.values(), ("", "primary", "skip", "reset"), ("Work  25:00", "Start", "Skip", "Reset"))
        for layer, action, sample in styles:
            layer.update(color=uniforms["light"], anchor="none", limitwidth=False, limitrows=False,
                         limituseellipsis=False,
                         text=script(f"const action = {json.dumps(action)};\n" + timer, sample))
            layer["visible"]["value"] = True
            layer["visible"]["script"] = layer["visible"]["script"].replace("/*CLOCK_LAYOUT*/", layout)
            if layer is not readout:
                layer["backgroundcolor"] = uniforms["accent"]
                layer["color"] = uniforms["base"]
                layer["padding"] = "10 6"
        indicator = deepcopy(readout)
        indicator.update(id=1002, name="Zen breathing indicator", text="●", pointsize=7, size="28 28",
                         maxwidth=28, maxrows=1, visible=dict(readout["visible"],
                             script=readout["visible"]["script"].replace("widgetX = 0", "widgetX = -235")),
                         alpha=update("engine.userProperties.resonant_reduced_motion ? 1 : "
                                      "0.68 + 0.32 * Math.sin(engine.runtime * Math.PI / 4)", 1))
        custom.append(indicator)
        ordered.append(indicator)
        # Keep the timer and its background in the same rendering group.
        next(m for m in selected if m["id"] == "clock-date")["layers"] = []
        custom.extend(layers.values())
    if number == 11:
        for index, key in ((41, "grain"), (341, "vhs_enabled")):
            layer = layers[index]
            layer["visible"] = update(f"Boolean(engine.userProperties.resonant_{key} && "
                                      "!engine.userProperties.resonant_reduced_motion)",
                                      overrides[key] and not low_motion)
    ordered.extend(layers.values())
    if number in (10, 11, 12):
        text = minimal_text(data, number, uniforms, prop)
        custom.extend(text)
        ordered.extend(text)
    preview_asset = preview(root, recipe_id)
    if preview_asset:
        art_assets.append(preview_asset)
    selected.append(dict(id=recipe_id, name=name + " artwork and layout", version=1, minimumReaderVersion=1,
                         required=True, dependencies={9: ["clock-date"], 10: ["font-assets"], 11: ["cinematic"]}.get(number, []),
                         layers=[l["id"] for l in custom],
                         propertyKeys=owned, assetPaths=art_assets, defaults={k: properties[k]["value"] for k in owned}))

    if number == 8:
        # The panel uses the original solid material from the music module.
        art_assets.extend(a for a in data["assets"] if a.endswith("/music_solid.json"))
    assets = sorted({a for m in selected for a in m["assetPaths"]})
    # Every look finds the Arabic fonts in presets/shared.
    for asset in [a for a in assets if not a.startswith("fonts/resonant_kit/")
                  and not (root / "assets" / a).is_file()]:
        dest = root / "assets" / asset
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(SOURCE / "assets" / asset, dest)
        if number == 11 and asset.endswith("/vhs.frag"):
            shader = dest.read_text(encoding="utf-8")
            guard = "if (intensity <= 0.0001) {\n\t\tgl_FragColor = source;\n\t\treturn;\n\t}"
            assert guard in shader
            shader = shader.replace("vec3(fineNoise + snow)", "vec3(fineNoise + snow, fineNoise + snow, fineNoise + snow)")
            shader = shader.replace("vec3(\n\t\tdot((leftRgb + centerRgb + rightRgb) * 0.3333333, vec3(0.2126, 0.7152, 0.0722))\n\t)",
                                    "dot((leftRgb + centerRgb + rightRgb) * 0.3333333, vec3(0.2126, 0.7152, 0.0722))")
            dest.write_text(shader.replace(guard, "if (intensity <= 0.0001) {\n\t\tgl_FragColor = source;\n\t} else {")
                            .replace("gl_FragColor = vec4(mix(source.rgb, color, intensity), source.a);",
                                     "gl_FragColor = vec4(mix(source.rgb, color, intensity), source.a);\n\t}"), encoding="utf-8")
        if number == 8 and asset.endswith("/dream_diffusion.frag"):
            # Wallpaper Engine translates the fragment entry point to HLSL
            # with a return value, so a bare return in the source is invalid.
            shader = dest.read_text(encoding="utf-8")
            guard = "if (intensity <= 0.0001) {\n\t\tgl_FragColor = source;\n\t\treturn;\n\t}"
            assert guard in shader
            dest.write_text(shader.replace(guard, "if (intensity <= 0.0001) {\n\t\tgl_FragColor = source;\n\t} else {")
                            .replace("gl_FragColor = vec4(diffused, source.a);",
                                     "gl_FragColor = vec4(diffused, source.a);\n\t}"), encoding="utf-8")
    data.update(assets=assets, layers=ordered, properties=properties)
    if number == 8:
        (root / "QUOTE-CREDITS.txt").write_text("Original English and Arabic text prepared for the Sakura recipe.\n", encoding="utf-8")
    data.pop("quoteLibrary", None)
    if 43 in layers:
        layers[43]["text"]["script"] = layers[43]["text"]["script"].replace("/*CREATOR_QUOTES*/''", "''")
    (root / "CREDITS.txt").write_text(
        f"{name}\nOriginal procedural artwork and layout for Wallpaper Creator.\n"
        "Reused runtime modules and shaders from the bundled CONTROL Resonant 1 kit.\n"
        + ("Bundled Arabic typefaces are distributed under their included SIL OFL notices.\n"
           if number <= 8 or number == 10 else "")
        + ("Media artwork and metadata come from the user's local media session at runtime.\n"
           "Fallback quote from the bundled Creator original quote collection.\n" if number == 2 else ""),
        encoding="utf-8")
    local_settings = {"resonant_local_events_rows", "resonant_quote_favorites",
                      "resonant_quote_exclusions", "resonant_quote_collections"}
    values = {k: spec["value"] for k, spec in properties.items()
              if "value" in spec and k not in local_settings}
    if number in (1, 6):
        values["resonant_title_text"] = PROFILES[number - 1][0]
    write(root / "settings.json", data)
    write(root / "control-look.json", values)
    write(root / "modules.json", dict(version=1, modules=selected))
    preset = dict(format="wallpaper-creator-kit", version=2, id=recipe_id,
                  brief=f"16.{number:02}", name=name, settings=values)
    if preview_asset:
        preset["preview"] = "assets/" + preview_asset
    write(root / "preset.json", preset)

if __name__ == "__main__":
    output = Path(sys.argv[1])
    for number in (map(int, sys.argv[2:]) if len(sys.argv) > 2 else range(1, 13)):
        build(output, number, False)
        build(output, number, True)

