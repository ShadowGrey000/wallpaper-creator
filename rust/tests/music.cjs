'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { execFileSync } = require('node:child_process');

const root = path.resolve(__dirname, '..');
const kit = path.resolve(root, '../presets/control-resonant-1');
const binary = process.argv[2] || path.join(root, 'target/release/wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'creator-music-'));
const options = { encoding: 'utf8', env: { ...process.env, WALLPAPER_CREATOR_KIT: kit } };
const cli = (...args) => execFileSync(binary, args, options).trim();
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const write = (file, data) => fs.writeFileSync(file, JSON.stringify(data));
const prefix = 'Resonant Kit - ';
const Vec3 = class { constructor(x, y, z) { Object.assign(this, { x, y, z }); } };
const playback = { PLAYBACK_PLAYING: 1, PLAYBACK_PAUSED: 2, PLAYBACK_STOPPED: 0 };
const compile = (script, globals) => vm.runInNewContext(
    script.replace(/export function (\w+)/g, 'exports.$1 = function $1') + '\nexports;',
    { ...globals, exports: {} }
);

try {
    const clip = path.join(temp, 'input.mp4');
    execFileSync('ffmpeg', ['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=320x180:r=30:d=1',
        '-f', 'lavfi', '-i', 'sine=frequency=440:duration=1', '-c:a', 'aac', clip], options);
    const config = path.join(temp, 'build.json');
    write(config, { video: { title: 'Music scratch', audio: 'auto' } });

    // Simulate a pre-music scene, then upgrade through the normal project updater.
    const legacy = path.join(temp, 'legacy-kit');
    fs.cpSync(kit, legacy, { recursive: true });
    fs.unlinkSync(path.join(legacy, 'modules.json'));
    const legacySettings = read(path.join(legacy, 'settings.json'));
    const musicLayers = new Set(['Bass response', 'Reactive particles', 'Album cover',
        'Album placeholder', 'Now playing', 'Now playing artist', 'Playback remaining',
        'Progress track', 'Progress fill']);
    legacySettings.layers = legacySettings.layers.filter(layer => !musicLayers.has(layer.name));
    legacySettings.assets = legacySettings.assets.filter(asset => !asset.includes('/music_'));
    for (const key of Object.keys(legacySettings.properties)) {
        if (key.startsWith('resonant_music_')) delete legacySettings.properties[key];
    }
    write(path.join(legacy, 'settings.json'), legacySettings);
    const project = cli('--build', clip, temp, config, legacy);
    const scenePath = path.join(path.dirname(project), 'scene.json');
    const old = read(project);
    old.workshopid = '987654321';
    old.general.properties.custom_toggle = { type: 'bool', value: true, index: 900, order: 900 };
    write(project, old);
    const legacyLayers = read(scenePath).objects;
    const spectrum = legacyLayers.find(layer => layer.name === prefix + 'Audio spectrum');
    const backup = cli('--update-features', project, kit);
    assert.deepEqual(read(path.join(backup, 'project.json')), old);

    const upgraded = read(project);
    assert.equal(upgraded.workshopid, old.workshopid);
    assert.deepEqual(upgraded.general.properties.custom_toggle, old.general.properties.custom_toggle);
    const scene = read(scenePath);
    assert.deepEqual(scene.objects.find(layer => layer.name === spectrum.name), spectrum);
    for (const layer of scene.objects.filter(layer => musicLayers.has(layer.name.slice(prefix.length)))) {
        assert.equal(typeof layer.visible === 'object' ? layer.visible.value : layer.visible, false, layer.name);
    }
    const settings = { resonant_music_replace_quotes: true, resonant_music_clock_color: true,
        resonant_music_particle_color: true, resonant_music_glow_color: true,
        resonant_music_bass: true, resonant_music_particles: true, resonant_music_route: 'bloom',
        resonant_music_cap: 0.5, resonant_music_attack: 1, resonant_music_amount: 1,
        resonant_quote_auto: true, resonant_audio_mute: true };
    const preset = path.join(temp, 'music.json');
    write(preset, { name: 'Music feature test', settings });
    cli('--apply-preset', project, preset);
    const reopened = read(cli('--save-preset', project, path.join(temp, 'saved'), 'Reopened music')).settings;
    for (const [key, value] of Object.entries(settings)) assert.equal(reopened[key], value, key);

    const userProperties = Object.fromEntries(Object.entries(upgraded.general.properties)
        .map(([key, spec]) => [key, spec.value]));
    const shared = {};
    let bins = Array(64).fill(0);
    let samples = 0;
    const engine = { userProperties, runtime: 0, frametime: 0.02,
        canvasSize: { x: 1280, y: 720 }, screenResolution: { x: 1280, y: 720 },
        registerAudioBuffers: () => ({ get average() { samples++; return bins; } }) };
    const layer = name => layers.get(prefix + name);
    const layers = new Map(scene.objects.map(config => [config.name, {
        name: config.name, visible: false, text: '', instance: {}, bursts: 0,
        stop() {}, play() {}, emitParticles(count) { this.bursts++; assert.ok(count <= 12); }
    }]));
    const thisScene = { getLayer: name => layers.get(name), enumerateLayers: () => [...layers.values()] };
    const globals = { engine, shared, thisScene, Vec3, MediaPlaybackEvent: playback };
    const configFor = name => scene.objects.find(item => item.name === prefix + name);
    const controller = compile(configFor('Bass response').visible.script, globals);
    const title = configFor('Custom title');
    const quote = compile(title.text.script, globals);
    const quoteVisibility = compile(title.visible.script, globals);
    const frame = (count = 1) => {
        for (let i = 0; i < count; i++) {
            engine.runtime += engine.frametime;
            controller.update();
            quote.update();
        }
    };
    const state = state => controller.mediaPlaybackChanged({ state });
    const timeline = (position, duration) => controller.mediaTimelineChanged({ position, duration });
    const metadata = (title, artist) => controller.mediaPropertiesChanged({ title, artist });
    const thumbnail = primaryColor => controller.mediaThumbnailChanged({ hasThumbnail: !!primaryColor, primaryColor });

    controller.init();
    quote.init();
    state(playback.PLAYBACK_PLAYING);
    frame();
    assert.equal(layer('Now playing').visible, false);
    assert.equal(layer('Reactive particles').visible, false);
    assert.equal(samples, 0);
    Object.assign(userProperties, settings);
    controller.applyUserProperties(settings);
    quote.applyUserProperties(settings);
    const initialQuote = quote.update();
    assert.ok(initialQuote);

    metadata('A named song', 'An artist');
    thumbnail(new Vec3(1, 0, 0));
    timeline(70, 120);
    frame(26);
    assert.equal(layer('Now playing').text, 'A named song');
    assert.equal(layer('Now playing artist').text, 'An artist');
    assert.equal(layer('Album cover').visible, true);
    assert.deepEqual(layer('Local clock').color, new Vec3(1, 0, 0));
    assert.deepEqual(thisScene.bloomtint, new Vec3(1, 0, 0));
    assert.deepEqual(layer('Dust motes').instance.colorn, new Vec3(1, 0, 0));
    assert.equal(quoteVisibility.update(), false);
    const beforeSeek = layer('Progress fill').scale.x;
    timeline(12, 120);
    frame();
    assert.ok(layer('Progress fill').scale.x < beforeSeek);
    state(playback.PLAYBACK_PAUSED);
    frame();
    const paused = layer('Playback remaining').text;
    frame(250);
    assert.equal(layer('Playback remaining').text, paused);
    assert.equal(layer('Now playing').visible, true);
    assert.equal(quoteVisibility.update(), false);
    state(playback.PLAYBACK_PLAYING);
    frame();
    state(playback.PLAYBACK_PAUSED);
    frame(305);
    assert.equal(layer('Now playing').visible, false);
    assert.equal(quoteVisibility.update(), userProperties.resonant_show_title);
    assert.equal(quote.update(), initialQuote);
    assert.equal(userProperties.resonant_quote_auto, true);

    state(playback.PLAYBACK_PLAYING);
    thumbnail(null);
    frame(26);
    const restoredColor = (color, key) => {
        const values = userProperties[key].split(' ').map(Number);
        for (const [i, channel] of ['x', 'y', 'z'].entries()) {
            assert.ok(Math.abs(color[channel] - values[i]) < 1e-9, key);
        }
    };
    restoredColor(layer('Local clock').color, 'resonant_clock_color');
    restoredColor(layer('Dust motes').instance.colorn, 'resonant_dust_tint');
    restoredColor(thisScene.bloomtint, 'resonant_bloom_tint');
    thumbnail(new Vec3(1, 0, 0));
    metadata('', '');
    timeline(0, 0);
    frame();
    assert.equal(layer('Now playing').text, 'Unknown track');
    assert.equal(layer('Now playing artist').text, '');
    assert.equal(layer('Album cover').visible, false);
    assert.equal(layer('Album placeholder').visible, true);
    assert.equal(layer('Progress track').visible, false);
    assert.equal(layer('Playback remaining').visible, false);
    state(playback.PLAYBACK_STOPPED);
    frame();
    assert.equal(layer('Now playing').text, '');

    const particles = layer('Reactive particles');
    const silence = Array(64).fill(0);
    bins = silence.map((_, i) => Number(i >= 24));
    const priorSamples = samples;
    frame(30);
    assert.equal(samples - priorSamples, 30);
    assert.equal(particles.bursts, 0);
    assert.equal(particles.instance.speed, 0.25);
    assert.ok(Math.abs(particles.instance.alpha - 0.475) < 0.001);
    const steady = particles.instance.alpha;
    frame(20);
    assert.ok(Math.abs(particles.instance.alpha - steady) < 0.001);
    bins = silence;
    frame(150);
    assert.equal(particles.instance.alpha, 0.25);
    assert.equal(particles.instance.size, 1);
    const asset = read(path.join(path.dirname(project), configFor('Reactive particles').particle));
    assert.equal(asset.emitter[0].rate, 5);
    assert.equal(asset.maxcount, 48);

    bins = silence.map((_, i) => Number(i < 8));
    frame();
    assert.equal(particles.bursts, 1);
    assert.ok(shared.resonantMusic.pulse <= 0.5 && shared.resonantMusic.pulse > 0.35);
    const baseGrade = userProperties.resonant_bloom_strength;
    const bloomField = scene.general.hdr ? 'bloomhdrstrength' : 'bloomstrength';
    assert.ok(thisScene[bloomField] > baseGrade);
    controller.applyUserProperties({ resonant_music_release: 20 });
    const bass = bins;
    bins = silence;
    frame(5);
    bins = bass;
    frame();
    assert.equal(particles.bursts, 1, 'A second rising peak within the cooldown must be ignored');
    frame(120);
    assert.equal(particles.bursts, 1);
    bins = silence;
    frame(150);
    bins = silence.map((_, i) => Number(i < 8));
    frame();
    assert.equal(particles.bursts, 2);
    bins = silence;
    controller.applyUserProperties({ resonant_music_bass: false, resonant_music_particles: false });
    frame();
    assert.equal(thisScene[bloomField], baseGrade);
    assert.equal(shared.resonantMusic.pulse, 0);
    assert.equal(particles.visible, false);
    console.log('Music SceneScript, upgrade compatibility and scratch save/reopen passed.');
} finally {
    fs.rmSync(temp, { recursive: true, force: true });
}
