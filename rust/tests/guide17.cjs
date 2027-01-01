'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const { pathToFileURL } = require('node:url');
const vm = require('node:vm');
const { execFileSync, spawn, spawnSync } = require('node:child_process');

const root = path.resolve(__dirname, '..');
const kit = path.resolve(root, '../presets/control-resonant-1');
const binary = process.argv[2] || path.join(root, 'target/release/wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'creator-guide17-'));
const options = { encoding: 'utf8', env: { ...process.env, WALLPAPER_CREATOR_KIT: kit } };
const cli = (...args) => execFileSync(binary, args, options).trim();

const Vec3 = class { constructor(x, y, z) { Object.assign(this, { x, y, z }); } };
function findChromiumBinary() {
    const candidates = [
        'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
        'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe'
    ];
    return candidates.find(p => fs.existsSync(p)) || null;
}

function getFreePort() {
    return new Promise((resolve, reject) => {
        const srv = net.createServer();
        srv.listen(0, '127.0.0.1', () => {
            const port = srv.address().port;
            srv.close(() => resolve(port));
        });
        srv.on('error', reject);
    });
}

function httpGetJson(url) {
    return new Promise((resolve, reject) => {
        http.get(url, res => {
            let body = '';
            res.on('data', d => body += d);
            res.on('end', () => {
                try { resolve(JSON.parse(body)); } catch (err) { reject(err); }
            });
        }).on('error', reject);
    });
}

async function verifyWebExportInHeadlessChromium(indexHtmlPath, profileDir) {
    const browserBin = findChromiumBinary();
    if (!browserBin || typeof WebSocket !== 'function') {
        return { verified: false, reason: 'No local Chromium binary or WebSocket support' };
    }
    const port = await getFreePort();
    const uri = pathToFileURL(indexHtmlPath).href;
    const proc = spawn(browserBin, [
        '--headless=new',
        '--remote-debugging-port=' + port,
        '--user-data-dir=' + profileDir,
        '--no-first-run',
        '--no-default-browser-check',
        '--disable-gpu',
        uri
    ], { stdio: 'ignore' });

    let ws = null;
    try {
        let target = null;
        for (let i = 0; i < 50; i++) {
            await new Promise(r => setTimeout(r, 150));
            try {
                const list = await httpGetJson(`http://127.0.0.1:${port}/json/list`);
                const page = list.find(t => t.type === 'page' && t.url && t.url.includes('index.html'));
                if (page) { target = page; break; }
            } catch {}
        }
        assert.ok(target, 'Headless Chromium did not open exported index.html');

        ws = new WebSocket(target.webSocketDebuggerUrl);
        await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });

        let nextId = 1;
        const pending = new Map();
        const runtimeErrors = [];
        ws.onmessage = ev => {
            const msg = JSON.parse(ev.data);
            if (msg.id && pending.has(msg.id)) {
                const { resolve, reject } = pending.get(msg.id);
                pending.delete(msg.id);
                if (msg.error) reject(new Error(msg.error.message));
                else resolve(msg.result);
            } else if (msg.method === 'Runtime.exceptionThrown' || msg.method === 'Log.entryAdded') {
                runtimeErrors.push(msg);
            }
        };
        const send = (method, params = {}) => new Promise((resolve, reject) => {
            const id = nextId++;
            pending.set(id, { resolve, reject });
            ws.send(JSON.stringify({ id, method, params }));
        });

        await send('Runtime.enable');
        await send('Log.enable');
        await new Promise(r => setTimeout(r, 250));

        const evalRes = await send('Runtime.evaluate', {
            returnByValue: true,
            expression: `(() => {
                const img = document.getElementById('backdrop');
                const widget = document.getElementById('clock-widget');
                const timeEl = document.getElementById('clock-time');
                const titleEl = document.getElementById('custom-title');
                const kf1 = evaluateClockKeyframes(1.0);
                render(new Date(2026, 11, 20, 14, 30, 45), 1.0);
                const at1 = {
                    opacity: widget.style.opacity,
                    transform: widget.style.transform,
                    time: timeEl.textContent,
                    title: titleEl.textContent
                };
                window.wallpaperPropertyListener.applyUserProperties({
                    web_clock_24h: { value: false },
                    web_custom_title: { value: 'Chromium Verified' }
                });
                render(new Date(2026, 11, 20, 14, 30, 45), 1.0);
                return {
                    imgComplete: Boolean(img && img.complete),
                    imgNaturalWidth: img ? img.naturalWidth : 0,
                    imgSrc: img ? img.getAttribute('src') : '',
                    kf1,
                    at1,
                    afterPropTime: timeEl.textContent,
                    afterPropTitle: titleEl.textContent
                };
            })()`
        });
        const data = evalRes.result && evalRes.result.value;
        assert.ok(data, 'Chromium Runtime.evaluate returned no data');
        assert.equal(runtimeErrors.length, 0, `Chromium reported errors: ${JSON.stringify(runtimeErrors)}`);
        assert.equal(data.imgComplete, true, 'Local backdrop asset must finish loading in Chromium');
        assert.ok(data.imgNaturalWidth > 0, 'Local backdrop asset must have positive naturalWidth');
        assert.equal(data.imgSrc, 'assets/custom-backdrop.svg');
        assert.ok(Math.abs(data.kf1.opacity - 0.5) < 1e-9, 'Chromium opacity at 1.0s must be 0.5');
        assert.deepEqual(data.kf1.position, [20, 10]);
        assert.equal(data.kf1.scale, 1);
        assert.equal(data.at1.opacity, '0.5');
        assert.equal(data.at1.transform, 'translate(20px, 10px) scale(1)');
        assert.equal(data.at1.time, '14:30:45');
        assert.equal(data.afterPropTime, '02:30:45 PM');
        assert.equal(data.afterPropTitle, 'Chromium Verified');

        await send('Browser.close');
        ws.close();
        ws = null;
        await new Promise(resolve => {
            proc.once('exit', resolve);
            setTimeout(resolve, 2000);
        });
        return { verified: true, browser: path.basename(browserBin) };
    } finally {
        if (ws) { try { ws.close(); } catch {} }
        if (!proc.killed) { try { proc.kill(); } catch {} }
    }
}

async function main() {
try {
    // Live weather changes the same settings as a person would: rain, wind and fog, then back.
    const weatherSource = fs.readFileSync(path.join(root, 'src/project/weather.js'), 'utf8')
        + '\n' + fs.readFileSync(path.join(root, 'src/project/ambient.js'), 'utf8');
    const fog = { instance: {} };
    const dust = { instance: {} };
    const sound = { playing: false, isPlaying() { return this.playing; }, stop() { this.playing = false; }, play() { this.playing = true; } };
    const weatherShared = {};
    const weatherLayers = new Map();
    const weatherEngine = {
        userProperties: {
            resonant_rain_enabled: false, resonant_rain_density: 0.35, resonant_rain_speed: 950,
            resonant_wind_speed: 0, resonant_wind_direction: 0, resonant_weather_quality: 1,
            resonant_fog_wind_influence: 1, resonant_dust_wind_influence: 1
        },
        frametime: 1 / 60,
        canvasSize: { x: 1280, y: 720 },
        screenResolution: { x: 1280, y: 720 },
        registerAsset: m => m
    };
    const weatherScene = {
        getLayer: name => ({ 'Fog (calm)': fog, 'Dust motes': dust, Thunder: sound })[name.slice('Resonant Kit - '.length)],
        createModelData: ({ shapes: [shape] }) => ({ buffer: shape.vertexBuffer, applyData() {} }),
        createLayer: layer => { weatherLayers.set(layer.name, layer); return layer; },
        destroyLayer: layer => weatherLayers.delete(layer.name),
        destroyModelData() {}
    };
    const weatherMod = vm.runInNewContext(
        weatherSource.replace(/export function /g, 'function ') + '\n({ init, update, applyUserProperties, destroy });',
        { engine: weatherEngine, thisScene: weatherScene, shared: weatherShared, Vec3,
          IScene: { BEFORE: 'before' }, IModelData: { POSITION: 'p', UV: 'u', COLOR: 'c' } }
    );
    weatherMod.init();
    weatherMod.update();
    assert.equal(weatherLayers.size, 0, 'the default should have no active rain layer');

    // A windy, rainy observation from the live weather helper.
    weatherMod.applyUserProperties({
        resonant_rain_enabled: true, resonant_rain_density: 0.74, resonant_rain_speed: 1142,
        resonant_wind_speed: 0.5, resonant_wind_direction: 18
    });
    weatherMod.update();
    assert.equal(weatherLayers.get('Rain streaks').visible, true, 'live rain should start the rain layer');
    assert.ok(weatherShared.resonantWeatherWind.x > 0, 'live wind should drive the shared wind');
    assert.ok(fog.instance.controlpoint7.x > 0, 'live wind should drive the fog');

    // Turning live weather off restores the person's own settings.
    weatherMod.applyUserProperties({
        resonant_rain_enabled: false, resonant_rain_density: 0.35, resonant_rain_speed: 950,
        resonant_wind_speed: 0, resonant_wind_direction: 0
    });
    weatherMod.update();
    assert.equal(weatherLayers.get('Rain streaks').visible, false, 'turning it off should stop the rain');
    assert.ok(fog.instance.controlpoint7.z > 10000, 'turning it off should calm the fog');
    weatherMod.destroy();

    // Separate offline Web wallpaper export with local asset, compatibility report, and keyframe playback.
    const webDir = path.join(temp, 'web-clock-export');
    const settingsPath = path.join(temp, 'web-settings.json');
    const keyframesPath = path.join(temp, 'web-keyframes.json');
    const localAssetPath = path.join(temp, 'custom-backdrop.svg');
    fs.writeFileSync(localAssetPath, '<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360" viewBox="0 0 640 360"><rect width="640" height="360" fill="#101828"/></svg>\n');
    fs.writeFileSync(settingsPath, JSON.stringify({
        resonant_show_clock: true,
        resonant_clock_24h: true,
        resonant_clock_seconds: true,
        resonant_bloom_enabled: true,
        resonant_crt_enabled: true
    }));
    fs.writeFileSync(keyframesPath, JSON.stringify({
        version: 1,
        tracks: {
            clock: {
                duration_secs: 2.0,
                looping: false,
                position: [
                    { time_secs: 0.0, x: 0.0, y: 0.0, interpolation: 'linear' },
                    { time_secs: 2.0, x: 40.0, y: 20.0, interpolation: 'linear' }
                ],
                opacity: [
                    { time_secs: 0.0, value: 0.0, interpolation: 'linear' },
                    { time_secs: 2.0, value: 1.0, interpolation: 'linear' }
                ],
                scale: [
                    { time_secs: 0.0, value: 1.0, interpolation: 'hold' },
                    { time_secs: 2.0, value: 1.5, interpolation: 'hold' }
                ]
            }
        }
    }));
    const webExport = JSON.parse(cli('--export-web', webDir, 'Offline Clock Test', settingsPath, keyframesPath, localAssetPath));
    assert.equal(webExport.report.output_type, 'web');
    assert.equal(webExport.report.offline_only, true);
    assert.equal(webExport.report.preserves_scene_export, true);
    assert.equal(webExport.asset_relative_path, 'assets/custom-backdrop.svg');
    const unsup = webExport.report.unsupported_scene_features.map(u => u.scene_key);
    assert.ok(unsup.includes('resonant_bloom_enabled'));
    assert.ok(unsup.includes('resonant_crt_enabled'));

    const webProj = JSON.parse(fs.readFileSync(path.join(webDir, 'project.json'), 'utf8'));
    assert.equal(webProj.type, 'web');
    assert.equal(webProj.file, 'index.html');
    assert.ok(fs.existsSync(path.join(webDir, webExport.asset_relative_path)));

    const webHtml = fs.readFileSync(path.join(webDir, 'index.html'), 'utf8');
    const webCss = fs.readFileSync(path.join(webDir, 'style.css'), 'utf8');
    const webJs = fs.readFileSync(path.join(webDir, 'app.js'), 'utf8');
    for (const content of [webHtml, webCss, webJs]) {
        assert.ok(!content.includes('http://') && !content.includes('https://'), 'Web export must stay 100% offline');
    }

    // Execute generated app.js in a minimal DOM sandbox to verify runtime clock + keyframe playback.
    const makeEl = () => ({ style: {}, textContent: '' });
    const dom = {
        'clock-widget': makeEl(),
        'clock-time': makeEl(),
        'clock-date': makeEl(),
        'custom-title': makeEl()
    };
    const webSandbox = {
        window: {},
        document: { getElementById: id => dom[id] || null },
        setInterval: () => 1,
        Date
    };
    vm.runInNewContext(webJs + '\nwindow.__evalKf = evaluateClockKeyframes; window.__render = render;', webSandbox);
    const kfAt1 = webSandbox.window.__evalKf(1.0);
    assert.ok(Math.abs(kfAt1.opacity - 0.5) < 1e-9, 'linear opacity at 1.0s must be 0.5');
    assert.deepEqual(Array.from(kfAt1.position), [20, 10]);
    assert.equal(kfAt1.scale, 1.0);

    webSandbox.window.__render(new Date(2026, 11, 20, 14, 30, 45), 1.0);
    assert.equal(dom['clock-time'].textContent, '14:30:45');
    assert.equal(dom['clock-widget'].style.opacity, '0.5');

    webSandbox.window.wallpaperPropertyListener.applyUserProperties({
        web_clock_24h: { value: false },
        web_custom_title: { value: 'Updated Web Title' }
    });
    assert.equal(dom['custom-title'].textContent, 'Updated Web Title');

    // Verify exported offline Web wallpaper in a real headless Chromium browser (Edge/Chrome CDP).
    const browserCheck = await verifyWebExportInHeadlessChromium(
        path.join(webDir, 'index.html'),
        path.join(temp, 'chromium-profile')
    );
    assert.equal(browserCheck.verified, true, `Expected headless Chromium verification: ${browserCheck.reason || ''}`);

    // Verify independent scratch Scene build, Scene overwrite guard, and SceneScript keyframe export.
    const synthMp4 = path.join(temp, 'synth-scene.mp4');
    execFileSync('ffmpeg', [
        '-y', '-f', 'lavfi', '-i', 'color=c=0x112233:s=320x180:d=1',
        '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-r', '30', synthMp4
    ], { stdio: 'ignore' });
    const sceneOutRoot = path.join(temp, 'scene-out');
    fs.mkdirSync(sceneOutRoot, { recursive: true });
    const builtSceneProjPath = cli('--build', synthMp4, sceneOutRoot);
    const builtSceneDir = path.dirname(builtSceneProjPath);
    const builtSceneProj = JSON.parse(fs.readFileSync(builtSceneProjPath, 'utf8'));
    assert.equal(builtSceneProj.type, 'scene', 'Existing Scene output must build independently as type=scene');
    assert.ok(fs.existsSync(path.join(builtSceneDir, 'scene.json')), 'Built Scene must contain scene.json');
    const sceneJsonBefore = fs.readFileSync(path.join(builtSceneDir, 'scene.json'), 'utf8');

    // Web export must refuse to overwrite an existing Scene project directory.
    const clobberAttempt = spawnSync(binary, ['--export-web', builtSceneDir, 'Clobber Check'], options);
    assert.notEqual(clobberAttempt.status, 0, 'Web export must refuse to overwrite a Scene project folder');
    assert.equal(fs.readFileSync(path.join(builtSceneDir, 'scene.json'), 'utf8'), sceneJsonBefore);

    // Export SceneScript keyframes into the real scratch Scene project without altering scene.json.
    const exportedScripts = JSON.parse(cli('--export-keyframes-scene', keyframesPath, builtSceneDir));
    assert.equal(exportedScripts.length, 1);
    const clockScriptPath = path.join(builtSceneDir, 'scripts', 'creator_keyframes_clock.js');
    assert.ok(fs.existsSync(clockScriptPath), 'SceneScript clock file must exist');
    assert.ok(fs.existsSync(path.join(builtSceneDir, 'keyframes.json')), 'keyframes.json must exist');
    assert.equal(fs.readFileSync(path.join(builtSceneDir, 'scene.json'), 'utf8'), sceneJsonBefore, 'scene.json must stay intact');
    const sceneScriptSrc = fs.readFileSync(clockScriptPath, 'utf8')
        .replace(/export function /g, 'function ');
    const thisLayer = { alpha: 1, scale: new Vec3(1, 1, 1), origin: new Vec3(0, 0, 5) };
    const sceneSandbox = { Vec3, engine: { runtime: 1.0 }, thisLayer };
    vm.runInNewContext(sceneScriptSrc + '\nthis.__eval = evaluateKeyframes; this.__update = update;', sceneSandbox);
    const sceneAt1 = sceneSandbox.__eval(1.0);
    assert.ok(Math.abs(sceneAt1.opacity - 0.5) < 1e-9, 'SceneScript linear opacity at 1.0s must be 0.5');
    assert.deepEqual(Array.from(sceneAt1.position), [20, 10]);
    assert.equal(sceneAt1.scale, 1.0);
    const updatedAlpha = sceneSandbox.__update(1.0);
    assert.ok(Math.abs(updatedAlpha - 0.5) < 1e-9);
    assert.ok(Math.abs(thisLayer.alpha - 0.5) < 1e-9);
    assert.equal(thisLayer.scale.x, 1.0);
    assert.equal(thisLayer.origin.x, 20);
    assert.equal(thisLayer.origin.y, 10);
    assert.equal(thisLayer.origin.z, 5);

    console.log(`guide17.cjs passed (browser=${browserCheck.browser})`);
} finally {
    await new Promise(r => setTimeout(r, 200));
    fs.rmSync(temp, { recursive: true, force: true });
}
}

main().catch(err => {
    console.error(err);
    process.exit(1);
});
