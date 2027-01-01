'use strict';
// Runs the scripts of keyframes, extra videos and lyrics from a real project.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { execFileSync, spawnSync } = require('node:child_process');

const root = path.resolve(__dirname, '..');
const kit = path.resolve(root, '../presets/control-resonant-1');
const binary = process.argv[2] || path.join(root, 'target/release/wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'creator-extras-'));
const options = { encoding: 'utf8', env: { ...process.env, WALLPAPER_CREATOR_KIT: kit, LOCALAPPDATA: temp } };
const cli = (...args) => execFileSync(binary, args, options).trim();
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const near = (a, b, text) => assert.ok(Math.abs(a - b) < 1e-6, `${text}: ${a} instead of ${b}`);

class Vec3 { constructor(x, y, z) { Object.assign(this, { x, y, z }); } }
const MediaPlaybackEvent = { PLAYBACK_STOPPED: 0, PLAYBACK_PLAYING: 1, PLAYBACK_PAUSED: 2 };

function run(script, extra = {}) {
    const sandbox = { Vec3, MediaPlaybackEvent, shared: {}, exports: {}, ...extra };
    vm.runInNewContext(script.replace(/export function (\w+)/g, 'exports.$1 = $1; function $1'), sandbox);
    return sandbox.exports;
}

try {
    const clip = (name, color) => {
        const file = path.join(temp, name);
        execFileSync('ffmpeg', ['-v', 'error', '-f', 'lavfi', '-i', `color=c=${color}:s=320x180:r=30:d=1`,
            '-c:v', 'libx264', '-pix_fmt', 'yuv420p', file]);
        return file;
    };
    const project = cli('--build', clip('day.mp4', 'orange'), path.join(temp, 'out'));
    const folder = path.dirname(project);
    const scene = () => read(path.join(folder, 'scene.json'));
    const layer = name => scene().objects.find(item => item.name === name);
    const before = scene();

    // Keyframes are attached by a feature update and by saving in the editor.
    const clock = 'Resonant Kit - Local clock';
    fs.writeFileSync(path.join(folder, 'keyframes.json'), JSON.stringify({
        version: 1,
        tracks: { clock: { duration_secs: 4, looping: true,
            position: [{ time_secs: 0, x: 0, y: 0 }, { time_secs: 2, x: 40, y: 20 }],
            opacity: [{ time_secs: 0, value: 0 }, { time_secs: 2, value: 1 }] } }
    }));
    cli('--update-features', project, kit);
    assert.equal(cli('--update-features', project, kit), 'Already current');
    const engine = { runtime: 1, userProperties: { resonant_clock_opacity: 0.8 } };
    const fade = run(layer(clock).alpha.script, { engine });
    near(fade.update(0.8), 0.4, 'half faded in');
    engine.runtime = 2;
    near(fade.update(0.8), 0.8, 'the opacity setting still counts');
    engine.runtime = 5;
    near(fade.update(0.8), 0.4, 'the timeline loops');
    assert.match(layer(clock).origin.script, /creatorTrack/);

    // Extra videos.
    const night = clip('night.mp4', 'navy'), dusk = clip('dusk.mp4', 'purple');
    cli('--set-videos', project, '07:00', dusk, '18:00', night, '20:30');
    const second = layer('Creator - Scene video 1'), third = layer('Creator - Scene video 2');
    assert.ok(second && third);
    for (const number of [1, 2]) {
        for (const file of [`models/creator_video_${number}.json`, `materials/creator_video_${number}.mp4`]) {
            assert.ok(fs.existsSync(path.join(folder, file)), file);
        }
    }
    const settings = Object.fromEntries(Object.entries(read(project).general.properties)
        .map(([key, value]) => [key, value.value]));
    const at = (item, when, more = {}) => {
        class FakeDate extends Date { constructor() { super(when); } }
        return run(item.alpha.script, { Date: FakeDate, engine: { userProperties: { ...settings, ...more } } }).update();
    };
    const day = (h, m, s = 0) => new Date(2027, 0, 1, h, m, s);
    assert.deepEqual([at(second, day(12, 0)), at(third, day(12, 0))], [0, 0], 'the main video shows at noon');
    near(at(second, day(18, 0, 2)), 0.5, 'dusk fades in over four seconds');
    assert.equal(at(second, day(19, 0)), 1);
    near(at(third, day(20, 30, 1)), 0.25, 'night fades in');
    assert.equal(at(second, day(20, 30, 1)), 1, 'dusk stays solid below the night video');
    assert.equal(at(third, day(3, 0)), 1, 'the last video runs past midnight');
    near(at(third, day(7, 0, 3)), 0.25, 'night fades out to the main video');
    const minute = new Date(3 * 60000 * 1000 + 60000 + 30000);
    assert.equal(at(second, minute, { creator_videos_mode: 'turn', creator_videos_minutes: 1 }), 1, 'videos take turns');

    // A feature update keeps added layers.
    cli('--update-features', project, kit);
    assert.ok(layer('Creator - Scene video 1'));

    // Lyrics.
    const lrc = path.join(temp, 'Some Artist - My Song.lrc');
    fs.writeFileSync(lrc, '[00:02.00]First\n[00:04.00]الثاني\n[00:06.00]\n');
    cli('--set-lyrics', project, lrc);
    const player = { runtime: 0, userProperties: { creator_lyrics_offset: 0 } };
    const lyrics = run(layer('Creator - Lyrics').text.script, { engine: player });
    assert.equal(lyrics.update(), '');
    lyrics.mediaPropertiesChanged({ title: 'My Song (Remastered 2011)', artist: 'Some Artist' });
    lyrics.mediaPlaybackChanged({ state: MediaPlaybackEvent.PLAYBACK_PLAYING });
    lyrics.mediaTimelineChanged({ position: 1, duration: 9 });
    assert.equal(lyrics.update(), '');
    player.runtime = 1.5;
    assert.equal(lyrics.update(), 'First');
    player.runtime = 3.5;
    assert.equal(lyrics.update(), 'الثاني');
    lyrics.mediaPlaybackChanged({ state: MediaPlaybackEvent.PLAYBACK_PAUSED });
    player.runtime = 60;
    assert.equal(lyrics.update(), 'الثاني', 'a pause keeps the line');
    lyrics.mediaTimelineChanged({ position: 2.5, duration: 9 });
    assert.equal(lyrics.update(), 'First', 'seeking back works');
    lyrics.mediaPropertiesChanged({ title: 'Another Song', artist: 'Some Artist' });
    assert.equal(lyrics.update(), '');

    // Everything comes off again.
    cli('--set-lyrics', project);
    cli('--set-videos', project);
    fs.rmSync(path.join(folder, 'keyframes.json'));
    cli('--update-features', project, kit);
    assert.deepEqual(scene().objects.map(item => item.name), before.objects.map(item => item.name));
    assert.deepEqual(scene().objects.find(item => item.name === clock), before.objects.find(item => item.name === clock));
    assert.ok(!Object.keys(read(project).general.properties).some(key => key.startsWith('creator_')));
    assert.ok(!fs.readdirSync(path.join(folder, 'materials')).some(name => name.startsWith('creator_video')));

    // Pictures build too, and a wrong time is refused.
    const picture = path.join(temp, 'hills.png');
    execFileSync('ffmpeg', ['-v', 'error', '-i', night, '-frames:v', '1', picture]);
    fs.writeFileSync(path.join(temp, 'still.json'), '{"picture":{"motion":"still"}}');
    assert.equal(read(cli('--build', picture, path.join(temp, 'picture'), path.join(temp, 'still.json'))).type, 'scene');
    assert.notEqual(spawnSync(binary, ['--set-videos', project, '25:00'], options).status, 0);
    console.log('extras.cjs passed');
} finally {
    fs.rmSync(temp, { recursive: true, force: true });
}
