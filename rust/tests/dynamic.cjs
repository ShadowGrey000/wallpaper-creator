'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { execFileSync, spawnSync } = require('node:child_process');

const kit = path.resolve(__dirname, '../../presets/control-resonant-1');
const binary = process.argv[2] || path.resolve(__dirname, '../target/release/wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'creator-dynamic-'));
const opts = { encoding: 'utf8', env: { ...process.env, WALLPAPER_CREATOR_KIT: kit } };
const cli = (...args) => execFileSync(binary, args, opts).trim();
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const write = (file, value) => fs.writeFileSync(file, JSON.stringify(value));
const dynamic = values => Object.fromEntries(
    Object.entries(values).map(([key, value]) => ['resonant_dynamic_' + key, value]));
const properties = file => Object.fromEntries(
    Object.entries(read(file).general.properties).filter(([, spec]) => 'value' in spec)
        .map(([key, spec]) => [key, spec.value]));

class Vec3 {
    constructor(x, y, z) { Object.assign(this, { x, y, z }); }
}
function load(script, exports, globals) {
    return vm.runInNewContext(script.replaceAll('export function ', 'function ')
        + '\n({' + exports.join(',') + '});', globals);
}
function simulate(scene, saved, overrides = {}) {
    const shared = {};
    const engine = {
        runtime: 0, frametime: 0.05, userProperties: { ...saved, ...overrides },
        canvasSize: { x: 320, y: 180 }, screenResolution: { x: 320, y: 180 },
        registerAsset: material => material
    };
    let now = new Date(2026, 11, 31, 23, 59);
    class FakeDate extends Date {
        constructor(...args) { super(...(args.length ? args : [now.valueOf()])); }
        static now() { return now.valueOf(); }
    }
    const byName = name => scene.objects.find(layer => layer.name === 'Resonant Kit - ' + name);
    const layers = new Map();
    const thisScene = {
        getLayer: () => undefined,
        createModelData: () => ({ applyData() {} }),
        createLayer: (layer) => { layers.set(layer.name, layer); return layer; },
        destroyLayer: layer => layers.delete(layer.name),
        destroyModelData() {}
    };
    const WeatherMath = Object.create(Math);
    let selections = 0;
    WeatherMath.random = () => { selections++; return 0.75; };
    const globals = { shared, engine, Vec3, Date: FakeDate, thisScene };
    const runtime = load(byName('Dynamic behavior input').visible.script,
        ['init', 'update', 'applyUserProperties', 'cursorClick', 'cursorMove'],
        { ...globals, Math: WeatherMath });
    const grade = byName('Dynamic grade').effects[0].passes[0].constantshadervalues;
    const uniform = key => load(grade[key].script, ['update'], globals).update();
    const weather = load(byName('Atmosphere controller').visible.script,
        ['init', 'update', 'applyUserProperties'], { ...globals, IScene: { BEFORE: 'before' },
            IModelData: { POSITION: 1, UV: 2, COLOR: 3 } });
    runtime.init();
    weather.init();
    const set = values => {
        Object.assign(engine.userProperties, values);
        runtime.applyUserProperties(values);
        weather.applyUserProperties(values);
    };
    const tick = (frames = 1) => {
        for (let i = 0; i < frames; i++) {
            engine.runtime += engine.frametime;
            runtime.update();
            weather.update();
        }
    };
    const date = (month, day, h, m) => { now = new Date(2026, month - 1, day, h, m); tick(); };
    const widget = (name, field, callbacks) => load(byName(name)[field].script, callbacks, {
        ...globals, thisLayer: { origin: new Vec3(100, 100, 0), scale: new Vec3(1, 1, 1),
            size: { x: 80, y: 40 } }
    });
    return { engine, shared, runtime, uniform, set, tick, date, layers, widget,
        selections: () => selections };
}

try {
    const clip = path.join(temp, 'input.mp4');
    execFileSync('ffmpeg', ['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=320x180:r=30:d=1',
        '-pix_fmt', 'yuv420p', clip], opts);
    const request = path.join(temp, 'create.json');
    write(request, { video: { title: 'Dynamic scratch', audio: 'mute' } });
    const project = cli('--build', clip, temp, request);
    const folder = path.dirname(project);
    const sceneFile = path.join(folder, read(project).file);
    const scene = read(sceneFile);
    const base = properties(project);
    const input = scene.objects.find(layer => layer.name.endsWith('Dynamic behavior input'));
    assert.equal(input.size, '320 180');
    assert.equal(input.alpha, '0');
    assert.ok(scene.objects.findIndex(layer => layer.name.endsWith('Dynamic grade'))
        > scene.objects.findIndex(layer => layer.name.endsWith('Bass response')));
    const shader = fs.readFileSync(path.join(folder, 'shaders/resonant_kit/effects/dynamic_grade.frag'), 'utf8');
    assert.ok(shader.indexOf('g_Ceiling /') > shader.indexOf('mix(vec3(luma)'));
    assert.equal(read(project).wallpaperCreatorModules.includes('dynamic'), true);

    const legacy = Object.fromEntries(Object.entries(base).filter(([key]) => !key.startsWith('resonant_dynamic_')));
    for (const settings of [base, legacy]) {
        const neutral = simulate(scene, settings);
        assert.equal(neutral.runtime.update(), false);
        assert.equal(neutral.shared.resonantDynamic.gradeActive, false);
        assert.equal(neutral.uniform('exposure'), 1);
        assert.equal(neutral.uniform('saturation'), 1);
        assert.equal(neutral.layers.size, 0);
    }

    const change = path.join(temp, 'settings.json');
    const chosen = dynamic({
        cycle: true, dawn_ev: 0.2, night_ev: -1, golden: true, sunset: '18:30',
        golden_minutes: 30, golden_strength: 0.5, night: true, night_start: '22:00',
        night_end: '06:00', night_cap: 0.4, themes: true, styles: 'Bright=1 1 1 / 2 / 1.4',
        schedule: '22:00=Bright;06:00=Deleted', idle: true, idle_seconds: 10,
        idle_fade: 1, minimal: 'double', smart: true, radius: 25, seasonal: true,
        snow_months: '12-02', fireflies_months: '06-08'
    });
    write(change, { ...chosen, resonant_show_title: true, resonant_show_clock: false,
        resonant_quote_auto: true });
    cli('--apply-preset', project, change);
    const saved = properties(project);
    for (const [key, value] of Object.entries(chosen)) assert.equal(saved[key], value);
    const preset = cli('--save-preset', project, temp, 'Dynamic test preset');
    const reopen = read(fs.statSync(preset).isDirectory() ? path.join(preset, 'preset.json') : preset);
    assert.equal(reopen.settings.resonant_dynamic_schedule, chosen.resonant_dynamic_schedule);
    write(change, dynamic({ schedule: '05:00=Day;05:00=Evening' }));
    assert.notEqual(spawnSync(binary, ['--apply-preset', project, change], opts).status, 0);
    assert.deepEqual(properties(project), saved);

    const api = simulate(read(sceneFile), saved);
    api.date(12, 31, 23, 59);
    const before = api.uniform('exposure');
    assert.ok(api.layers.has('Snowflakes'));
    api.date(1, 1, 0, 1);
    assert.ok(Math.abs(before - api.uniform('exposure')) < 0.025);
    assert.ok(api.layers.get('Snowflakes').visible);
    api.date(1, 1, 2, 0);
    assert.ok(api.uniform('exposure') > 2);
    assert.equal(api.uniform('ceiling'), 0.4);
    api.date(1, 1, 6, 0);
    assert.equal(api.uniform('ceiling'), 2);
    api.set(dynamic({ cycle: false }));
    api.tick();
    assert.equal(api.uniform('exposure'), 1);
    api.date(6, 1, 18, 0);
    assert.equal(api.uniform('warmth'), 0);
    assert.equal(api.layers.get('Snowflakes').visible, false);
    assert.ok(api.layers.has('Fireflies'));
    api.date(6, 1, 18, 30);
    assert.equal(api.uniform('warmth'), 0.5);
    api.date(6, 1, 19, 0);
    assert.equal(api.uniform('warmth'), 0);
    api.date(6, 1, 18, 30);
    api.set(dynamic({ golden_strength: 0 }));
    api.tick();
    assert.equal(api.uniform('warmth'), 0);

    const move = x => api.runtime.cursorMove({ worldPosition: { x, y: 100 } });
    api.engine.runtime = 9;
    move(100);
    api.engine.runtime = 18.9;
    api.tick();
    assert.equal(api.shared.resonantDynamic.idle, 0);
    api.engine.runtime = 19;
    api.tick(10);
    assert.ok(api.layers.has('Light rays'));
    const partial = api.shared.resonantDynamic.idle;
    assert.ok(partial > 0 && partial < 0.35);
    move(100);
    api.tick(21);
    assert.ok(!api.layers.has('Light rays'));

    api.set({ resonant_title_click_quotes: false, resonant_date_click_calendar: true,
        resonant_show_date: true });
    const quote = api.widget('Custom title', 'visible', ['update']);
    const clock = api.widget('Local clock', 'visible', ['update']);
    const titleOpacity = api.widget('Custom title', 'alpha', ['update']);
    const dateOpacity = api.widget('Weekday and date', 'alpha', ['update']);
    api.shared.resonantKitCalendarView = { year: 2026, month: 5 };
    const calendar = api.widget('Next month button', 'visible', ['init', 'update', 'cursorClick']);
    assert.equal(calendar.init(), true);
    assert.equal(quote.update(), true);
    assert.equal(clock.update(), false);
    move(164);
    for (let i = 0; i < 10; i++) titleOpacity.update();
    assert.ok(titleOpacity.update() < 0.13);
    for (const x of [166, 164, 171, 168]) {
        move(x);
        assert.ok(titleOpacity.update() < 0.13);
        assert.equal(dateOpacity.update(), saved.resonant_date_opacity);
    }
    calendar.cursorClick();
    assert.equal(api.shared.resonantKitCalendarView.month, 6);
    move(182);
    for (let i = 0; i < 10; i++) titleOpacity.update();
    assert.equal(titleOpacity.update(), saved.resonant_title_opacity);

    const titleText = api.widget('Custom title', 'text', ['init', 'update']);
    const visibleText = titleText.init();
    assert.ok(visibleText && visibleText !== saved.resonant_title_text);
    const click = () => api.runtime.cursorClick({ worldPosition: { x: 290, y: 95 } });
    click();
    assert.equal(quote.update(), true);
    api.tick(3);
    click();
    assert.equal(quote.update(), false);
    assert.equal(calendar.update(), false);
    assert.equal(clock.update(), false);
    api.tick(8);
    click();
    api.tick(3);
    click();
    assert.equal(quote.update(), true);
    assert.equal(calendar.update(), true);
    assert.equal(clock.update(), false);
    assert.equal(titleText.update(), visibleText);
    assert.deepEqual(properties(project), saved);

    const randomConfig = dynamic({ random: true, themes: false, cycle: false, night: false, golden: false,
        styles: 'Cold=0.8 0.9 1 / -1 / 1;Warm=1 0.9 0.8 / 1 / 1', pool: 'Cold;Missing;Warm' });
    const random = simulate(scene, saved, randomConfig);
    assert.equal(random.uniform('exposure'), 2);
    random.date(6, 30, 12, 0);
    random.set(dynamic({ pool: 'Warm;Cold' }));
    random.tick();
    assert.equal(random.uniform('exposure'), 2);
    assert.equal(random.selections(), 1);
    const empty = simulate(scene, saved, { ...randomConfig, ...dynamic({ pool: '' }) });
    assert.equal(empty.uniform('exposure'), 1);
    assert.equal(empty.selections(), 0);

    // Turn the saved scratch kit into a fixture with the pre-dynamic schema and assets.
    const oldKit = path.dirname(preset);
    const oldManifest = path.join(oldKit, 'modules.json');
    const composition = read(oldManifest);
    const newModule = composition.modules.find(module => module.id === 'dynamic');
    const oldSettingsFile = path.join(oldKit, 'settings.json');
    const oldSettings = read(oldSettingsFile);
    oldSettings.layers = oldSettings.layers.filter(layer => !newModule.layers.includes(layer.id));
    oldSettings.assets = oldSettings.assets.filter(asset => !newModule.assetPaths.includes(asset));
    for (const key of newModule.propertyKeys) {
        delete oldSettings.properties[key];
        delete reopen.settings[key];
    }
    composition.modules = composition.modules.filter(module => module.id !== 'dynamic');
    composition.selected = composition.selected.filter(id => id !== 'dynamic');
    write(oldManifest, composition);
    write(oldSettingsFile, oldSettings);
    write(preset, reopen);
    write(request, { video: { title: 'Legacy scratch', audio: 'mute' } });
    const oldProject = cli('--build', clip, temp, request, oldKit);
    const oldScene = path.join(path.dirname(oldProject), read(oldProject).file);
    assert.ok(!read(oldScene).objects.some(layer => layer.name.endsWith('Dynamic grade')));
    const backup = cli('--update-features', oldProject, kit);
    const defaults = properties(oldProject);
    for (const [key, value] of Object.entries(base)) {
        if (key.startsWith('resonant_dynamic_')) assert.equal(defaults[key], value);
    }
    assert.deepEqual(properties(path.join(backup, 'project.json')).resonant_show_clock, false);
    const upgraded = simulate(read(oldScene), defaults);
    assert.equal(upgraded.runtime.update(), false);
    assert.equal(upgraded.shared.resonantDynamic.gradeActive, false);
    assert.equal(upgraded.layers.size, 0);
    console.log('Dynamic settings, validation, generated scene/assets, fake clock, weather and pointer runtime OK');
} finally {
    fs.rmSync(temp, { recursive: true, force: true });
}
