'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { execFileSync } = require('node:child_process');

const kit = path.resolve(__dirname, '../../presets/control-resonant-1');
const binary = process.argv[2] || path.resolve(__dirname, '../target/release/wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'creator-weather-'));
const options = { encoding: 'utf8', env: { ...process.env, WALLPAPER_CREATOR_KIT: kit } };
const cli = (...args) => execFileSync(binary, args, options).trim();
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const write = (file, value) => fs.writeFileSync(file, JSON.stringify(value));
const controllerName = 'Resonant Kit - Atmosphere controller';
const weatherGroup = 'resonant_precipitation_group';

function simulate(script, defaults, width, height) {
    class Vec3 { constructor(x, y, z) { Object.assign(this, { x, y, z }); } }
    const fog = { instance: {} };
    const dust = { instance: {} };
    const sound = {
        playing: false, starts: 0, volume: 0,
        isPlaying() { return this.playing; },
        stop() { this.playing = false; },
        play() { this.playing = true; this.starts++; }
    };
    const shared = {};
    const engine = {
        userProperties: defaults, frametime: 1 / 60,
        canvasSize: { x: width, y: height }, screenResolution: { x: width, y: height },
        registerAsset: material => material
    };
    const layers = new Map();
    const scene = {
        getLayer: name => ({ 'Dust motes': dust, 'Fog (calm)': fog, Thunder: sound })[
            name.slice('Resonant Kit - '.length)],
        createModelData: ({ shapes: [shape] }) => ({
            buffer: shape.vertexBuffer, applyData({ vertexBuffer }) { assert.equal(vertexBuffer, this.buffer); }
        }),
        createLayer: (layer, index) => {
            assert.equal(index, 'before');
            layers.set(layer.name, layer);
            return layer;
        },
        destroyLayer: layer => layers.delete(layer.name),
        destroyModelData() {}
    };
    let randomState = 271;
    const random = Object.create(Math);
    random.random = () => {
        randomState = (Math.imul(randomState, 1664525) + 1013904223) >>> 0;
        return randomState / 2 ** 32;
    };
    const scriptModule = vm.runInNewContext(script.replace(/export function /g, 'function ') +
        '\n({ init, update, applyUserProperties, destroy });', {
        engine, thisScene: scene, shared, Vec3, IScene: { BEFORE: 'before' },
        IModelData: { POSITION: 'position', UV: 'uv', COLOR: 'color' }, Math: random
    });
    scriptModule.init();
    function frame() {
        assert.equal(scriptModule.update(), false);
    }
    function particles(name) {
        const buffer = layers.get(name).model.buffer;
        const result = [];
        for (let n = 0; n < buffer.length; n += 36) {
            if (buffer[n + 8] === 0) break;
            result.push({
                x: (buffer[n] + buffer[n + 27]) / 2, y: (buffer[n + 1] + buffer[n + 28]) / 2,
                diameter: Math.hypot(buffer[n + 9] - buffer[n], buffer[n + 10] - buffer[n + 1])
            });
        }
        return result;
    }
    const apply = values => scriptModule.applyUserProperties(values);
    frame();
    assert.equal(layers.size, 0);
    assert.ok(fog.instance.controlpoint7.z > 10000);

    apply({
        resonant_rain_enabled: true, resonant_rain_density: 1, resonant_rain_angle: 69,
        resonant_snow_enabled: true, resonant_snow_density: 1, resonant_weather_quality: 0.8,
        resonant_wind_speed: 1, resonant_wind_direction: 0, resonant_dust_wind_influence: 0
    });
    frame();
    assert.ok(fog.instance.controlpoint7.x > 0);
    assert.ok(dust.instance.controlpoint7.z > 10000);
    assert.ok(shared.resonantWeatherWind.x > 0);
    const before = particles('Snowflakes');
    assert.ok(before[0].diameter > before[1].diameter);
    assert.ok(particles('Rain streaks').length + before.length <= 384);
    apply({ resonant_wind_direction: 180, resonant_dust_wind_influence: 1 });
    frame();
    const after = particles('Snowflakes');
    assert.ok(fog.instance.controlpoint7.x < 0 && dust.instance.controlpoint7.x < 0);
    assert.ok(after[0].x < before[0].x);
    assert.ok(after[0].y - before[0].y < after[1].y - before[1].y);
    assert.equal(before.length, after.length);
    assert.ok(Math.abs(after[1].y - before[1].y) < 10);
    for (const angle of [-69, 69]) {
        apply({ resonant_rain_angle: angle, resonant_wind_direction: angle > 0 ? 0 : 180 });
        frame();
        const vertices = layers.get('Rain streaks').model.buffer;
        assert.equal(Math.sign(vertices[18] - vertices[0]), Math.sign(angle));
        const corners = [false, false];
        const snowQuadrants = new Set();
        for (let i = 0; i < 180; i++) {
            frame();
            for (const p of particles('Rain streaks')) {
                if (p.y > 0 && p.y < height * 0.15 && p.x >= 0 && p.x < width) {
                    if (p.x < width * 0.15) corners[0] = true;
                    if (p.x > width * 0.85) corners[1] = true;
                }
            }
            for (const p of particles('Snowflakes')) {
                if (p.x >= 0 && p.x < width && p.y >= 0 && p.y < height)
                    snowQuadrants.add((p.x > width / 2 ? 1 : 0) + (p.y > height / 2 ? 2 : 0));
            }
        }
        assert.ok(corners.every(Boolean), 'lower corners get rain at ' + angle);
        assert.equal(snowQuadrants.size, 4);
    }
    apply({ resonant_rain_enabled: false, resonant_snow_enabled: false });
    frame();
    assert.ok([...layers.values()].every(layer => !layer.visible));
    apply({ resonant_snow_enabled: true, resonant_snow_density: 0.1 });
    frame();
    assert.ok(layers.get('Snowflakes').visible);
    assert.ok(particles('Snowflakes').length <= Math.floor(17 * width * height / (1920 * 1080)));
    const frames = count => { for (let i = 0; i < count; i++) frame(); };
    const mesh = name => layers.get(name)?.model.buffer;
    const alphas = name => Array.from(mesh(name) || []).filter((_, i) => i % 36 === 8);
    const liveCount = name => alphas(name).filter(alpha => alpha > 0).length;
    apply({ resonant_snow_enabled: false, resonant_fireflies_enabled: true });
    frames(75);
    const first = alphas('Fireflies').slice(0, 3);
    frames(25);
    const second = alphas('Fireflies').slice(0, 3);
    assert.ok(first.every(value => value > 0));
    assert.notEqual(first[0], second[0]);
    assert.notEqual(first[0] / second[0], first[1] / second[1]);
    let sawBoundary = false;
    for (let f = 0; f < 1800; f++) {
        frame();
        const buffer = mesh('Fireflies');
        for (let i = 0; i < 32 * 36; i += 36) {
            const x = (buffer[i] + buffer[i + 27]) / 2;
            const y = (buffer[i + 1] + buffer[i + 28]) / 2;
            if (Math.min(x, width - x, y, height - y) < 3) {
                sawBoundary = true;
                assert.ok(buffer[i + 8] < 0.02);
            }
        }
    }
    assert.ok(sawBoundary);
    apply({ resonant_fireflies_enabled: false, resonant_embers_enabled: true,
        resonant_embers_rate: 25, resonant_embers_trails: true, resonant_embers_lifetime: 1.5 });
    frames(40);
    assert.equal(mesh('Fireflies'), undefined);
    assert.ok(liveCount('Embers and sparks') > 3);
    apply({ resonant_embers_rate: 0 });
    frames(10);
    assert.ok(liveCount('Embers and sparks') > 0);
    frames(90);
    assert.equal(mesh('Embers and sparks'), undefined);

    apply({ resonant_foliage_enabled: true, resonant_foliage_tint_override: true,
        resonant_foliage_tint: '0.2 0.6 0.8', resonant_foliage_count: 70 });
    frames(60);
    assert.ok(liveCount('Falling leaves') > 0);
    const green = mesh('Falling leaves')[6];
    const beforeWind = mesh('Falling leaves')[0];
    apply({ resonant_wind_direction: 0 });
    frames(5);
    assert.ok(mesh('Falling leaves')[0] > beforeWind);
    const fogPosition = { ...fog.instance.controlpoint7 };
    apply({ resonant_foliage_type: 'petal', resonant_foliage_tint: '0.7 0.4 0.1' });
    frames(30);
    assert.equal(mesh('Falling leaves')[6], green);
    assert.ok(Math.abs(mesh('Falling petals')[6] - 0.4) < 1e-6);
    assert.deepEqual({ ...fog.instance.controlpoint7 }, fogPosition);
    frames(1081);
    assert.equal(mesh('Falling leaves'), undefined);
    assert.ok(liveCount('Falling petals') > 0);

    apply({ resonant_rays_enabled: true, resonant_rays_drift: 0 });
    for (const x of [0, 1]) {
        for (const y of [0, 1]) {
            apply({ resonant_rays_origin_x: x, resonant_rays_origin_y: y });
            frame();
            const buffer = mesh('Light rays');
            const origin = (x + 2 * y) * 9;
            assert.ok(buffer[origin + 3] === 0);
            assert.ok(buffer[origin + 4] === 0);
            assert.equal(buffer[27], width);
            assert.equal(buffer[28], height);
            const stationary = Array.from(buffer);
            frames(120);
            assert.deepEqual(Array.from(buffer), stationary);
        }
    }
    apply({ resonant_rays_drift: 0.8 });
    const stationary = Array.from(mesh('Light rays'));
    frames(60);
    assert.notDeepEqual(Array.from(mesh('Light rays')), stationary);

    apply({ resonant_rain_enabled: true, resonant_rain_density: 1, resonant_snow_enabled: true,
        resonant_snow_density: 1, resonant_embers_rate: 45, resonant_embers_lifetime: 6,
        resonant_foliage_count: 90, resonant_foliage_type: 'leaf', resonant_fireflies_enabled: true,
        resonant_fireflies_count: 100, resonant_weather_quality: 0.25 });
    frames(450);
    const names = ['Rain streaks', 'Snowflakes', 'Falling leaves', 'Falling petals', 'Fireflies',
        'Embers and sparks'];
    assert.ok(names.reduce((n, name) => n + liveCount(name), 0) <= 120);
    assert.ok(names.filter(name => liveCount(name)).length >= 5);

    assert.equal(sound.starts, 0);
    apply({ resonant_lightning_enabled: true, resonant_lightning_interval: 15,
        resonant_thunder_enabled: true, resonant_thunder_delay: 2 });
    let wait = 0;
    while (!mesh('Lightning glow') && wait++ < 1801) frame();
    assert.ok(wait > 900 && wait <= 1801);
    frames(20);
    assert.ok(mesh('Lightning glow')[8] > 0.05 && mesh('Lightning glow')[8] <= 0.09);
    apply({ resonant_lightning_enabled: false });
    assert.equal(mesh('Lightning glow'), undefined);
    frames(180);
    assert.equal(sound.starts, 0);
    apply({ resonant_lightning_enabled: true, resonant_thunder_volume: 40 });
    frames(1950);
    assert.equal(sound.starts, 1);
    assert.equal(sound.volume, 0.4);
    apply({ resonant_thunder_mute: true });
    assert.equal(sound.isPlaying(), false);
    scriptModule.destroy();
    assert.equal(layers.size, 0);
}

try {
    const clip = path.join(temp, 'input.mp4');
    execFileSync('ffmpeg', ['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=320x180:r=30:d=1',
        '-pix_fmt', 'yuv420p', clip], options);
    const legacy = path.join(temp, 'legacy-kit');
    fs.cpSync(kit, legacy, { recursive: true });
    fs.unlinkSync(path.join(legacy, 'modules.json'));
    const legacyFile = path.join(legacy, 'settings.json');
    const config = read(legacyFile);
    const start = config.properties[weatherGroup].order;
    const end = config.properties.resonant_sky_lighting_group_end.order;
    for (const [key, spec] of Object.entries(config.properties)) {
        if (spec.order >= start && spec.order <= end) delete config.properties[key];
    }
    config.layers = config.layers.filter(layer => !['Atmosphere controller', 'Thunder'].includes(layer.name));
    for (const layer of config.layers) {
        if (layer.particle) layer.particle = layer.particle.replace('_wind.json', '.json');
    }
    config.assets = config.assets.filter(asset => !/weather_|_wind\.json/.test(asset));
    write(legacyFile, config);
    const request = path.join(temp, 'request.json');
    write(request, { video: { title: 'Weather scratch' } });
    const project = cli('--build', clip, temp, request, legacy);
    const before = read(project);
    before.workshopid = '987654321';
    before.general.properties.scratch_custom = { type: 'bool', value: true, index: 900, order: 900 };
    write(project, before);
    const scenePath = path.join(path.dirname(project), 'scene.json');
    const oldScene = read(scenePath);
    const backup = cli('--update-features', project, kit);
    assert.deepEqual(read(path.join(backup, 'project.json')), before);
    const updated = read(project);
    assert.equal(updated.workshopid, before.workshopid);
    assert.deepEqual(updated.general.properties.scratch_custom, before.general.properties.scratch_custom);
    const scene = read(scenePath);
    for (const name of ['Rain on glass', 'Water ripples', 'Bass response']) {
        const byName = layer => layer.name === 'Resonant Kit - ' + name;
        assert.deepEqual(scene.objects.find(byName), oldScene.objects.find(byName));
    }
    const controller = scene.objects.find(layer => layer.name === controllerName);
    assert.ok(scene.objects.indexOf(controller) < scene.objects.findIndex(layer => layer.name.endsWith('Rain on glass')));
    const defaults = Object.fromEntries(Object.entries(updated.general.properties).map(([key, spec]) => [key, spec.value]));
    for (const key of ['rain_enabled', 'snow_enabled', 'fireflies_enabled', 'embers_enabled',
        'foliage_enabled', 'rays_enabled', 'lightning_enabled', 'thunder_enabled'])
        assert.equal(defaults['resonant_' + key], false);
    const thunder = scene.objects.find(layer => layer.name === 'Resonant Kit - Thunder');
    assert.equal(thunder.startsilent, true);
    assert.equal(thunder.playbackmode, 'single');
    assert.equal(thunder.volume, 0);
    assert.ok(fs.statSync(path.join(path.dirname(project), thunder.sound[0])).size > 0);
    assert.equal(defaults.resonant_wind_speed, 0);

    const preset = path.join(temp, 'weather.json');
    const settings = { resonant_wind_direction: 180, resonant_wind_speed: 0.77,
        resonant_fog_wind_influence: 0, resonant_dust_wind_influence: 0.22, resonant_rain_enabled: true,
        resonant_snow_enabled: true, resonant_weather_quality: 0.55, resonant_rain_angle: -62,
        resonant_rain_density: 0.9, resonant_rain_length: 60, resonant_rain_width: 2,
        resonant_rain_speed: 1200, resonant_rain_tint: '0.25 0.75 1', resonant_snow_density: 0.77,
        resonant_fireflies_enabled: true, resonant_fireflies_count: 60, resonant_fireflies_radius: 24,
        resonant_ambient_seed: 1301, resonant_embers_rate: 0, resonant_embers_trails: true,
        resonant_embers_zone_center: 0.3, resonant_embers_zone_height: 0.18,
        resonant_foliage_type: 'petal', resonant_foliage_tint: '0.1 0.2 0.3',
        resonant_rays_spread: 90, resonant_rays_origin_y: 0, resonant_rays_drift: 0,
        resonant_lightning_interval: 59, resonant_thunder_volume: 32, resonant_thunder_mute: true };
    write(preset, { settings });
    cli('--apply-preset', project, preset);
    const reopened = read(cli('--save-preset', project, path.join(temp, 'saved'), 'Reopened weather')).settings;
    for (const [key, value] of Object.entries(settings)) assert.equal(reopened[key], value, key);
    const invalid = path.join(temp, 'invalid.json');
    write(invalid, { settings: { resonant_lightning_interval: 1 } });
    const beforeInvalid = read(project);
    assert.throws(() => cli('--apply-preset', project, invalid));
    assert.deepEqual(read(project), beforeInvalid);
    simulate(controller.visible.script, defaults, 2520, 1080);
    simulate(controller.visible.script, defaults, 1080, 1920);
    console.log('Weather scratch export, legacy upgrade, save/reopen, rain and snow regressions,');
    console.log('ambient motion and drain, ray corners, storm cancellation, shared budget and teardown passed.');
} finally {
    fs.rmSync(temp, { recursive: true, force: true });
}
