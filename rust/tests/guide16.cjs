'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { execFileSync } = require('node:child_process');

const kitPath = process.argv[2] || path.resolve(__dirname, '../../presets');
const creator = process.argv[3] || path.resolve(__dirname, '../target/release/wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'creator-recipe-tests-'));
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const invoke = (exe, args) => execFileSync(exe, args, { encoding: 'utf8', windowsHide: true }).trim();
const cli = (...args) => invoke(creator, args);
const names = ['resonant-2', 'nocturne', 'neon-drive', 'orbit', 'aurora', 'frost', 'ember', 'sakura'];
const minimalNames = ['zen', 'terminal', 'vintage', 'pure'];
const variantNames = [...names, ...minimalNames].map(n => n + '-low-motion');
const selected = process.argv.length > 4 ? process.argv.slice(4) : [...names, ...minimalNames, ...variantNames];
class Vec {
    constructor(x, y, z, w) { Object.assign(this, { x, y, z, w }); }
}
function load(code, hooks, globals) {
    return vm.runInNewContext(code.replaceAll('export function ', 'function ') +
        '\n({' + hooks.join(',') + '})', { Vec2: Vec, Vec3: Vec, Vec4: Vec, ...globals });
}

function spectrum(scene, props, width, height, samples, isRing) {
    const layers = [];
    const engine = { userProperties: props, frametime: 1 / 60,
        canvasSize: new Vec(width, height), screenResolution: new Vec(width, height),
        registerAudioBuffers: () => ({ left: samples }), registerAsset: () => 'bar' };
    const thisScene = { createLayer: () => { const layer = {}; layers.push(layer); return layer; } };
    const code = scene.objects.find(l => l.name.endsWith('Audio spectrum')).alpha.script;
    const run = load(code, ['init', 'update'], { engine, thisScene, shared: {}, IScene: { BEFORE: -1 } });
    run.init();
    run.update();
    if (isRing) {
        const axis = Math.min(width, height);
        assert.ok(layers.every(l => Math.hypot(l.origin.x - width / 2, l.origin.y - height / 2)
            + 32 * l.scale.x < axis / 2));
        if (samples[0] === 0) assert.ok(layers.every(l => l.scale.x === 6 / 64));
    } else {
        const visible = layers.filter(l => l.visible);
        assert.ok(visible.length >= 16);
        assert.ok(visible.every(l => l.origin.y + 32 * l.scale.y < height * 0.48));
        assert.ok(Math.abs((visible[0].origin.x + visible.at(-1).origin.x) / 2 - width / 2) < 0.001);
    }
}

function weather(scene, props) {
    const layers = new Map();
    const engine = { userProperties: props, frametime: 1 / 60,
        canvasSize: new Vec(1920, 1080), screenResolution: new Vec(1920, 1080), registerAsset: String };
    const thisScene = {
        getLayer: () => null,
        createLayer: layer => { layers.set(layer.name, layer); return layer; },
        createModelData: ({ shapes: [shape] }) => ({ buffer: shape.vertexBuffer, applyData() {} }),
        destroyLayer: layer => layers.delete(layer.name),
        destroyModelData() {},
    };
    const code = scene.objects.find(l => l.name.endsWith('Atmosphere controller')).visible.script;
    const run = load(code, ['init', 'update', 'applyUserProperties', 'destroy'], {
        engine, thisScene, shared: {}, IModelData: {}, IScene: { BEFORE: -1 },
    });
    run.init();
    const frame = n => { for (let i = 0; i < n; i++) run.update(); };
    const count = name => {
        const layer = layers.get(name);
        return layer?.visible ? layer.model.buffer.filter((a, i) => i % 36 === 8 && a > 0).length : 0;
    };
    return { frame, count, apply: run.applyUserProperties, destroy: run.destroy, layers };
}

function checkMinimal(id, scene, props, uniforms) {
    const [theme] = id.split('-');
    const lowMotion = id.endsWith('-low-motion');
    const layer = name => scene.objects.find(l => l.name.endsWith(name));
    const runtime = 9;
    const engine = { userProperties: { ...props }, runtime, registerAsset: () => {},
        canvasSize: new Vec(1920, 1080), screenResolution: new Vec(1920, 1080) };
    const shared = {};
    let now = new Date(2026, 11, 20, 11, 11).getTime();
    class Clock extends Date {
        constructor() { super(now); }
        static now() { return now; }
    }
    const globals = { engine, shared, Date: Clock };
    const tick = ms => { now += ms; engine.runtime += ms / 1000; };
    if (theme === 'zen') {
        assert.ok(scene.objects.indexOf(layer('Recipe artwork')) < scene.objects.indexOf(layer('Pomodoro readout')));
        const timer = load(layer('Pomodoro readout').text.script, ['update'], globals);
        const primary = load(layer('Pomodoro primary button').text.script, ['cursorClick', 'update'], globals);
        const skip = load(layer('Pomodoro skip button').text.script, ['cursorClick'], globals);
        const leaves = load(uniforms.leaves.script, ['update'], globals);
        const indicator = load(layer('Zen breathing indicator').alpha.script, ['update'], globals);
        assert.equal(timer.update(), 'Work  25:00');
        assert.equal(leaves.update(), lowMotion ? 0 : 1);
        const firstOpacity = indicator.update();
        primary.cursorClick();
        tick(1000);
        assert.equal(indicator.update() === firstOpacity, lowMotion);
        assert.equal(timer.update(), 'Work  24:59');
        assert.equal(leaves.update(), 0);
        skip.cursorClick();
        assert.equal(timer.update(), 'Short break  05:00');
        assert.equal(leaves.update(), lowMotion ? 0 : 1);
        assert.equal(shared.resonantPomodoro.cycle, 1);
        timer.update();
        assert.equal(shared.resonantPomodoro.cycle, 1);
        engine.userProperties.resonant_zen_leaves = false;
        skip.cursorClick();
        primary.cursorClick();
        tick(25 * 60000);
        assert.match(timer.update(), /Complete/);
        assert.equal(shared.resonantPomodoro.completed, 1);
        assert.match(timer.update(), /Complete/);
        assert.equal(shared.resonantPomodoro.completed, 1);
        primary.cursorClick();
        assert.equal(leaves.update(), 0);

        for (const [w, h] of [[2560, 1080], [360, 640], [320, 240]]) {
            engine.screenResolution = new Vec(w, h);
            for (const name of ['Pomodoro readout', 'Pomodoro primary button', 'Zen breathing indicator']) {
                const thisLayer = {};
                assert.equal(load(layer(name).visible.script, ['update'], { ...globals, thisLayer }).update(), true);
                const zoom = Math.max(w / 1920, h / 1080);
                assert.ok(Math.abs(thisLayer.origin.x - 960) + 60 * thisLayer.scale.x < w / zoom / 2);
                assert.ok(Math.abs(thisLayer.origin.y - 540) + 24 * thisLayer.scale.y < h / zoom / 2);
            }
        }
    } else {
        const clocks = { terminal: ['Terminal clock', 'Terminal date'], vintage: ['Vintage date stamp'],
            pure: ['Pure clock', 'Pure date'] }[theme].map(name => {
            const thisLayer = {};
            const spec = layer(name);
            return { spec, thisLayer, ...load(spec.text.script, ['init', 'update'], { ...globals, thisLayer }) };
        });
        const [clock, date] = clocks;
        assert.equal(clock.init(), theme === 'vintage' ? '2026-12-20' : '11:11');
        if (date) assert.equal(date.init(), '2026-12-20');
        now = new Date(2026, 11, 20, 20, 8).getTime();
        if (theme === 'terminal') {
            if (lowMotion) assert.equal(props.resonant_reduced_motion, true);
            assert.equal(clock.update(), '20:08');
            assert.match(clock.thisLayer.font, /RobotoMono-Regular/);
            assert.equal(uniforms.scanlines.value, 0.045);
            assert.equal(clock.thisLayer.origin.x, date.thisLayer.origin.x);
            assert.equal(clock.spec.horizontalalign, 'left');
            engine.userProperties.resonant_terminal_digits = 'arabic';
            assert.equal([...clock.update()].reverse().join(''), '٢٠:٠٨');
            assert.equal([...date.update()].reverse().join(''), '٢٠٢٦-١٢-٢٠');
            assert.match(clock.thisLayer.font, /NotoSansArabic-Regular/);
        }
        if (theme === 'vintage') {
            const scratches = load(uniforms.scratch.script, ['update'], globals);
            const grain = load(layer('Film grain').visible.script, ['update'], globals);
            const vhs = load(layer('VHS').visible.script, ['update'], globals);
            assert.equal(grain.update(), !lowMotion);
            assert.equal(vhs.update(), false);
            engine.userProperties.resonant_grain = false;
            assert.equal(grain.update(), false);
            const hits = [];
            for (let frame = 0; frame < 60 * 45; frame++) {
                engine.runtime = frame / 60;
                const { x, z } = scratches.update();
                if (z > 0) hits.push(x);
            }
            if (lowMotion) assert.equal(hits.length, 0);
            else {
                assert.ok(hits.length > 0 && hits.length < 90);
                assert.equal(new Set(hits).size, 5);
            }
            engine.userProperties.resonant_vhs_enabled = true;
            assert.equal(vhs.update(), !lowMotion);
            engine.userProperties.resonant_reduced_motion = true;
            assert.equal(vhs.update(), false);
            assert.equal(clock.update(), '2026-12-20');
        }
        if (theme === 'pure') {
            if (lowMotion) assert.equal(props.resonant_reduced_motion, true);
            assert.equal(date.spec.visible.user, 'resonant_show_date');
            assert.equal(props.resonant_show_date, false);
            const before = clock.thisLayer.origin;
            engine.userProperties.resonant_show_date = true;
            clock.update();
            assert.deepEqual(clock.thisLayer.origin, before);
        }
        for (const [w, h] of [[2560, 1080], [360, 640], [320, 240]]) {
            engine.screenResolution = new Vec(w, h);
            for (const item of clocks) {
                item.update();
                const zoom = Math.max(w / 1920, h / 1080);
                const { origin, scale } = item.thisLayer;
                assert.ok(Math.abs(origin.x - 960) < w / zoom / 2);
                assert.ok(Math.abs(origin.y - 540) < h / zoom / 2);
                assert.ok(scale.x > 0 && scale.x === scale.y);
            }
        }
    }
}

function checkMinimalFiles(id, project, scene, portable, manifest, folder) {
    const theme = id.split('-')[0];
    const root = path.dirname(portable);
    const modules = read(path.join(root, 'modules.json')).modules;
    const settings = read(path.join(root, 'settings.json'));
    const moduleIds = new Set(modules.map(m => m.id));
    const expected = { zen: ['clock-date'], terminal: ['font-assets'], vintage: ['cinematic'], pure: [] };
    assert.deepEqual([...moduleIds].sort(), [id, 'core', ...expected[theme]].sort());
    assert.deepEqual(modules.find(m => m.id === id).dependencies, expected[theme]);
    for (const module of modules) {
        assert.ok(module.dependencies.every(dep => moduleIds.has(dep)));
        assert.ok(project.wallpaperCreatorModules.includes(module.id));
        assert.ok(module.assetPaths.every(asset => settings.assets.includes(asset)));
    }
    assert.ok(settings.assets.every(name => !/particle|audio|music|blur|dream_diffusion/i.test(name)));
    const preview = fs.readFileSync(path.join(root, manifest.preview));
    assert.equal(preview.subarray(1, 4).toString(), 'PNG');
    for (const asset of settings.assets) {
        assert.ok(fs.statSync(path.join(folder, asset)).size > 0, asset);
    }
    for (const item of scene.objects) {
        for (const effect of item.effects || []) {
            if (!settings.assets.includes(effect.file)) {
                assert.doesNotMatch(effect.file || '', /guide16|resonant_kit/);
                continue;
            }
            for (const dep of read(path.join(folder, effect.file)).dependencies) {
                assert.ok(settings.assets.includes(dep), dep);
            }
        }
    }
    assert.doesNotMatch(JSON.stringify(scene), /registerAudioBuffers|createParticle|wallpaper_audio/);
    assert.match(fs.readFileSync(path.join(folder, 'CREDITS.txt'), 'utf8'), /Original procedural artwork/);
    if (theme === 'terminal') {
        assert.ok(settings.assets.includes('fonts/resonant_kit/NotoSansArabic-Regular.ttf'));
        assert.match(fs.readFileSync(path.join(folder, 'fonts/resonant_kit/Noto-Arabic-OFL.txt'), 'utf8'),
            /SIL OPEN FONT LICENSE/);
    }
    if (theme === 'pure') {
        assert.equal(scene.objects.filter(l => l.text).length, 2);
        assert.ok(settings.assets.every(asset => /guide16\/pure|previews\/recipe/.test(asset)));
    }
    if (theme === 'vintage') {
        const shader = fs.readFileSync(path.join(folder, 'shaders/guide16', id + '.frag'), 'utf8');
        assert.match(shader, /col = mix\(g_Base, g_Accent, smoothstep/);
    }
}

function checkRecipe(id, scene, props) {
    const art = scene.objects.find(l => l.name.endsWith('Recipe artwork'));
    const uniforms = art.effects[0].passes[0].constantshadervalues;
    if (minimalNames.includes(id.split('-')[0])) checkMinimal(id, scene, props, uniforms);
    if (id.startsWith('resonant-2') || id.startsWith('ember')) {
        const average = Array(64).fill(0);
        const engine = { userProperties: props, frametime: 1 / 60,
            registerAudioBuffers: () => ({ average }) };
        const bass = load(uniforms.bass.script, ['update'], { engine });
        assert.equal(bass.update(), 0);
        average.fill(2);
        for (let i = 0; i < 180; i++) bass.update();
        assert.ok(bass.update() <= (id.startsWith('ember') ? 0.12 : 0.20));
        if (id.endsWith('low-motion')) assert.equal(bass.update(), 0);
        else assert.ok(bass.update() > 0.1);
        average.fill(0);
        for (let i = 0; i < 180; i++) bass.update();
        assert.equal(bass.update(), 0);
    }
    if (id.startsWith('nocturne')) {
        const layers = Object.fromEntries(scene.objects.map(l => [l.name, { ...l }]));
        const engine = { userProperties: props, frametime: 0.015,
            canvasSize: new Vec(2560, 1080), screenResolution: new Vec(360, 640) };
        const thisScene = { getLayer: name => layers[name] };
        const event = { PLAYBACK_PLAYING: 1, PLAYBACK_STOPPED: 0 };
        const code = layers['Resonant Kit - Nocturne media controller'].visible.script;
        const run = load(code, ['init', 'update', 'mediaPlaybackChanged', 'mediaPropertiesChanged',
            'mediaThumbnailChanged'], { engine, thisScene, MediaPlaybackEvent: event });
        run.init();
        const quote = layers['Resonant Kit - Nocturne quote'];
        const cover = layers['Resonant Kit - Album cover'];
        assert.equal(quote.alpha, 1);
        run.mediaPropertiesChanged({ title: 'Track', artist: 'Artist' });
        run.mediaThumbnailChanged({ hasThumbnail: true });
        run.mediaPlaybackChanged({ state: event.PLAYBACK_PLAYING });
        for (let i = 0; i < 45; i++) run.update();
        assert.equal(cover.alpha, 1);
        assert.equal(layers['Resonant Kit - Now playing artist'].text, 'Artist');
        run.mediaPlaybackChanged({ state: event.PLAYBACK_STOPPED });
        run.update();
        if (id.endsWith('low-motion')) assert.equal(quote.alpha, 1);
        else assert.ok(quote.alpha > 0 && cover.alpha > 0);
        for (let i = 0; i < 45; i++) run.update();
        assert.equal(quote.alpha, 1);
        assert.equal(cover.alpha, 0);
        const controllerIndex = scene.objects.findIndex(l => l.name.endsWith('Atmosphere controller'));
        assert.ok(controllerIndex < scene.objects.findIndex(l => l.name.endsWith('Nocturne card')));
    }
    if (id === 'neon-drive') spectrum(scene, props, 2560, 1080, Array(64).fill(1), false);
    if (id === 'orbit') {
        spectrum(scene, props, 1080, 1920, Array(64).fill(0), true);
        spectrum(scene, props, 1080, 1920, Array(64).fill(1), true);
    }
    if (id.startsWith('aurora')) {
        const engine = { userProperties: { ...props }, runtime: 0 };
        const { update } = load(uniforms.phase.script, ['update'], { engine });
        assert.equal(update(), 0);
        engine.runtime = 20;
        if (id.endsWith('low-motion')) {
            assert.equal(props.resonant_reduced_motion, true);
            assert.equal(props.resonant_recipe_drift, false);
            assert.equal(props.resonant_fireflies_enabled, false);
            assert.equal(update(), 0);
        } else {
            assert.equal(update(), 0.5);
            engine.runtime = 40;
            assert.equal(update(), 0);
            engine.userProperties.resonant_recipe_drift = false;
            engine.runtime = 50;
            assert.equal(update(), 0);
        }
    }
    if (id.startsWith('frost')) {
        const sim = weather(scene, props);
        sim.frame(1);
        const panel = scene.objects.find(l => l.name.endsWith('Frost reading panel'));
        assert.equal(panel.effects[0].passes[0].constantshadervalues.blur.user, 'resonant_recipe_panel_blur');
        if (id.endsWith('low-motion')) {
            assert.equal(props.resonant_reduced_motion, true);
            assert.equal(props.resonant_snow_enabled, false);
            assert.equal(sim.count('Near snowflakes'), 0);
            assert.equal(sim.count('Far snowflakes'), 0);
        } else {
            assert.ok(sim.count('Near snowflakes') > 0);
            assert.ok(sim.count('Far snowflakes') > sim.count('Near snowflakes'));
            sim.apply({ resonant_recipe_near_snow: false });
            sim.frame(1);
            assert.equal(sim.count('Near snowflakes'), 0);
            assert.ok(sim.count('Far snowflakes') > 0);
            assert.equal(props.resonant_recipe_panel_blur, 0);
        }
        sim.destroy();
    }
    if (id.startsWith('ember')) {
        const sim = weather(scene, props);
        if (id.endsWith('low-motion')) {
            assert.equal(props.resonant_reduced_motion, true);
            assert.equal(props.resonant_embers_enabled, false);
            assert.equal(props.resonant_recipe_bass_enabled, false);
            sim.frame(15);
            assert.equal(sim.count('Embers and sparks'), 0);
        } else {
            sim.apply({ resonant_weather_quality: 1, resonant_embers_rate: 45, resonant_embers_lifetime: 6 });
            sim.frame(15);
            const buffer = sim.layers.get('Embers and sparks').model.buffer;
            assert.ok(buffer[1] < 1080 * 0.15 + 60);
            sim.frame(430);
            assert.ok(sim.count('Embers and sparks') > 0 && sim.count('Embers and sparks') <= 480);
            sim.apply({ resonant_embers_enabled: false });
            sim.frame(420);
            assert.equal(sim.count('Embers and sparks'), 0);
        }
        sim.destroy();
    }
    if (id.startsWith('sakura')) {
        if (id.endsWith('low-motion')) {
            assert.equal(props.resonant_reduced_motion, true);
            assert.equal(props.resonant_foliage_enabled, false);
        }
        const layers = scene.objects;
        const en = layers.find(l => l.name.endsWith('Sakura English quote'));
        const ar = layers.find(l => l.name.endsWith('Sakura Arabic quote'));
        assert.ok(layers.findIndex(l => l.name.endsWith('Atmosphere controller')) <
            layers.findIndex(l => l.name.endsWith('Sakura quote panel')));
        const engine = { userProperties: props, canvasSize: new Vec(360, 640),
            screenResolution: new Vec(360, 640) };
        const position = (layer) => {
            const thisLayer = { size: new Vec(680, 260) };
            const origin = load(layer.origin.script, ['update'], { engine, thisLayer }).update();
            assert.ok(thisLayer.scale.x * thisLayer.size.x < 360);
            assert.ok(thisLayer.scale.y * thisLayer.size.y < 90);
            return { y: origin.y, font: thisLayer.font };
        };
        assert.match(position(ar).font, /Tajawal/);
        assert.match(position(en).font, /NotoSans/);
        assert.ok(position(en).y > position(ar).y);
        assert.match(props[ar.text.user], /[\u0600-\u06ff]/);
        assert.ok(props[en.text.user].length > 120);
    }
}

try {
    const clips = {};
    for (const [kind, size] of Object.entries({ wide: '864x360', portrait: '360x640', white: '640x360' })) {
        clips[kind] = path.join(temp, kind + '.mp4');
        const source = kind === 'white' ? 'color=white:size=' + size : 'testsrc2=size=' + size;
        invoke('ffmpeg', ['-v', 'error', '-f', 'lavfi', '-i', source + ':rate=24', '-t', '1',
            '-c:v', 'libx264', '-crf', '28', clips[kind]]);
    }
    if (selected.some(id => minimalNames.includes(id.split('-')[0]))) {
        clips.quiet = path.join(temp, 'quiet.mp4');
        invoke('ffmpeg', ['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=size=864x360:rate=24',
            '-f', 'lavfi', '-i', 'sine=frequency=440', '-t', '1', '-c:v', 'libx264', '-c:a', 'aac', clips.quiet]);
    }
    for (const id of selected) {
        const source = path.join(kitPath, id);
        const preset = path.join(source, 'preset.json');
        const manifest = fs.readFileSync(preset);
        const out = path.join(temp, id);
        const portable = path.join(out, 'portable');
        fs.mkdirSync(portable, { recursive: true });
        const importedPreset = cli('--bundle-preset', preset, portable, id);
        const copied = read(importedPreset);
        const original = read(preset);
        assert.deepEqual(copied.settings, original.settings);
        const request = path.join(out, 'request.json');
        if (id === 'frost') {
            copied.settings.resonant_recipe_panel_blur = 0;
            fs.writeFileSync(importedPreset, JSON.stringify(copied));
            assert.equal(read(importedPreset).settings.resonant_recipe_panel_blur, 0);
        }
        fs.writeFileSync(request, JSON.stringify({ profile: 'clean', video: { mp4_budget_mb: 1 } }));
        const minimal = minimalNames.includes(id.split('-')[0]);
        const kind = minimal ? 'quiet' : id.startsWith('orbit') || id.startsWith('sakura') ? 'portrait' : id.startsWith('frost') ? 'white' : 'wide';
        const project = read(cli('--build', clips[kind], out, request, importedPreset));
        const folder = path.join(out, kind);
        const scene = read(path.join(folder, 'scene.json'));
        const props = Object.fromEntries(Object.entries(project.general.properties).map(([k, v]) => [k, v.value]));
        for (const [key, value] of Object.entries(copied.settings)) {
            if (Object.hasOwn(props, key)) assert.deepEqual(props[key], value, key);
        }
        assert.ok(copied.preview, id + ' missing preview');
        const previewBytes = fs.readFileSync(path.join(path.dirname(importedPreset), copied.preview));
        assert.equal(previewBytes.subarray(1, 4).toString(), 'PNG', id + ' preview not PNG');
        assert.ok(fs.statSync(path.join(folder, copied.preview.replace(/^assets\//, ''))).size > 0);
        assert.ok(project.wallpaperCreatorModules.includes(id));
        assert.ok(fs.statSync(path.join(folder, 'CREDITS.txt')).size > 0);
        const bytes = fs.statSync(path.join(folder, 'materials', 'wallpaper_video.tex')).size;
        assert.ok(bytes < 1024 * 1024);
        assert.deepEqual(fs.readFileSync(preset), manifest);
        checkRecipe(id, scene, props);
        if (minimal) checkMinimalFiles(id, project, scene, importedPreset, copied, folder);
        console.log(id, kind, bytes + ' bytes', 'export, portable reopen, settings and runtime checks passed');
    }
} finally {
    fs.rmSync(temp, { recursive: true, force: true });
}
