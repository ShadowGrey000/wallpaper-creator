'use strict';

const audio = engine.registerAudioBuffers(engine.AUDIO_RESOLUTION_64);
const bloomStrengthProperty = '/*CREATOR_MUSIC_BLOOM*/';
const prefix = 'Resonant Kit - ';
const bands = [0, 0, 0];
let settings;
let armed = true;
let lastBeat = -Infinity;
let pulse = 0;
let state = null;
let pauseUntil = 0;
let enabled = true;
let title = '';
let artist = '';
let accent = null;
let duration = 0;
let position = 0;
let timelineAt = 0;
let layers;
let clockLayers;
let dust;
let bloomApplied = false;
const transitions = {};

const clamp = (n, low, high) => Math.max(low, Math.min(high, n));
const prop = key => settings['resonant_music_' + key];
const playing = () => state === MediaPlaybackEvent.PLAYBACK_PLAYING;
const active = () => enabled && (playing() ||
    (state === MediaPlaybackEvent.PLAYBACK_PAUSED && engine.runtime < pauseUntil));

function clearTrack() {
    title = '';
    artist = '';
    accent = null;
    duration = 0;
}

export function mediaStatusChanged(event) {
    enabled = event.enabled;
    if (!enabled) {
        state = null;
        clearTrack();
    }
}

export function mediaPlaybackChanged(event) {
    position = currentPosition();
    timelineAt = engine.runtime;
    state = event.state;
    if (state === MediaPlaybackEvent.PLAYBACK_PAUSED) pauseUntil = engine.runtime + 6;
    if (state === MediaPlaybackEvent.PLAYBACK_STOPPED) clearTrack();
}

function clean(value) {
    return typeof value === 'string' ? value.replace(/\s+/g, ' ').trim() : '';
}

export function mediaPropertiesChanged(event) {
    const nextTitle = clean(event.title);
    const nextArtist = clean(event.artist);
    if (title !== nextTitle || artist !== nextArtist) {
        duration = 0;
        if (!nextTitle && !nextArtist) accent = null;
    }
    title = nextTitle;
    artist = nextArtist;
}

export function mediaThumbnailChanged(event) {
    accent = event.hasThumbnail ? event.primaryColor : null;
}

export function mediaTimelineChanged(event) {
    duration = Number.isFinite(event.duration) && event.duration > 0 &&
        Number.isFinite(event.position) ? event.duration : 0;
    position = duration > 0 ? clamp(event.position, 0, duration) : 0;
    timelineAt = engine.runtime;
}

function currentPosition() {
    return duration > 0
        ? clamp(position + (playing() ? engine.runtime - timelineAt : 0), 0, duration)
        : 0;
}

// Wallpaper Engine supplies ordered bins without documented Hz boundaries.
// Bounds select an inclusive window within the fixed bass, mid and treble bands.
function sampleAudio(dt) {
    const cap = prop('cap');
    const low = Math.round(prop('low_bin'));
    const high = Math.round(prop('high_bin'));
    const first = Math.min(low, high);
    const last = Math.max(low, high);
    const sample = audio.average;
    for (let band = 0; band < bands.length; band++) {
        const start = Math.max(first, [0, 8, 24][band]);
        const end = Math.min(last, [7, 23, 63][band]);
        let total = 0;
        for (let i = start; i <= end; i++) total += clamp(Number(sample[i]) || 0, 0, 1);
        const target = end >= start ? Math.min(cap, total / (end - start + 1) * prop('gain')) : 0;
        const ms = prop(target > bands[band] ? 'attack' : 'release');
        bands[band] = clamp(target + (bands[band] - target) * Math.exp(-dt * 1000 / ms), 0, cap);
        if (bands[band] < 0.0001) bands[band] = 0;
    }
}

function updateAudio(dt) {
    const listens = prop('bass') || prop('particles');
    if (!listens) {
        bands.fill(0);
        pulse = 0;
        armed = true;
        lastBeat = -Infinity;
        return 0;
    }
    sampleAudio(dt);
    pulse *= Math.exp(-dt / 0.13);
    if (pulse < 0.001) pulse = 0;
    const threshold = prop('threshold');
    if (bands[0] < threshold * 0.65) armed = true;
    if (!armed || bands[0] < threshold) return 0;
    armed = false;
    if (engine.runtime - lastBeat < prop('cooldown') / 1000) return 0;
    lastBeat = engine.runtime;
    pulse = bands[0];
    return bands[0];
}

function setLabel(layer, value) {
    if (layer.text !== value) layer.text = value;
}

function layoutPanel(show) {
    const canvas = engine.canvasSize;
    const screen = engine.screenResolution;
    const fill = Math.max(screen.x / canvas.x, screen.y / canvas.y) || 1;
    const width = Math.min(canvas.x, screen.x / fill);
    const height = Math.min(canvas.y, screen.y / fill);
    const scale = Math.min(1, width / 560, height / 300);
    const clock = shared.resonantKitWidgetOffsets && shared.resonantKitWidgetOffsets.clock;
    const left = (canvas.x - width) / 2 + 20 * scale;
    const right = left + width - 40 * scale;
    const bottom = (canvas.y - height) / 2 + 20 * scale;
    const top = bottom + height - 40 * scale;
    const nearRight = clock && clock.originX >= canvas.x / 2;
    const nearX = clock ? clock.originX + (nearRight ? -380 : 380) * scale : right;
    const x = clamp(nearX, left + 205 * scale, right - 205 * scale);
    const adjacent = clock && Math.abs(x - clock.originX) >= 365 * scale;
    const nearY = clock ? clock.originY + (adjacent ? 0 : (clock.originY >= canvas.y / 2 ? -160 : 160) * scale)
        : bottom + 95 * scale;
    const y = clamp(nearY, bottom + 85 * scale, top - 75 * scale);
    const put = (layer, dx, dy) => {
        layer.origin = new Vec3(x + dx * scale, y + dy * scale, 0);
        layer.scale = new Vec3(scale, scale, 1);
    };
    put(layers.cover, -168, 0);
    put(layers.placeholder, -168, 0);
    put(layers.title, -115, 33);
    put(layers.artist, -115, -14);
    put(layers.time, -115, -53);
    put(layers.track, -15, -67);
    layers.cover.visible = show && Boolean(accent);
    layers.placeholder.visible = show && !accent;
    layers.title.visible = show;
    layers.artist.visible = show && Boolean(artist);
    const progress = show && prop('progress') && duration > 0;
    const current = currentPosition();
    const length = duration ? current / duration : 0;
    layers.time.visible = progress;
    layers.track.visible = progress;
    layers.fill.visible = progress && length > 0;
    layers.fill.origin = new Vec3(x + (-115 + 100 * length) * scale, y - 67 * scale, 0);
    layers.fill.scale = new Vec3(scale * length, scale, 1);
    const seconds = Math.ceil(duration - current);
    setLabel(layers.time, progress
        ? (seconds > 0 ? '-' : '') + Math.floor(seconds / 60) + ':' + ('0' + (seconds % 60)).slice(-2)
        : '');
    setLabel(layers.title, show ? title || 'Unknown track' : '');
    setLabel(layers.artist, show ? artist : '');
}

export function init() {
    settings = Object.assign({}, engine.userProperties);
    layers = {};
    for (const [key, name] of Object.entries({
        cover: 'Album cover', placeholder: 'Album placeholder', title: 'Now playing',
        artist: 'Now playing artist', time: 'Playback remaining', track: 'Progress track', fill: 'Progress fill',
        particles: 'Reactive particles'
    })) layers[key] = thisScene.getLayer(prefix + name);
    for (const layer of Object.values(layers)) layer.visible = false;
    layers.particles.stop();
    dust = thisScene.getLayer(prefix + 'Dust motes');
    clockLayers = thisScene.enumerateLayers().filter(layer =>
        layer.name === prefix + 'Local clock' ||
        layer.name.startsWith(prefix + 'Flip clock slot ') ||
        layer.name.startsWith(prefix + 'Flip clock sep '));
    shared.resonantMusic = {};
    return false;
}

export function applyUserProperties(changed) {
    Object.assign(settings, changed);
}

function colorParts(color) {
    return typeof color === 'string' ? color.trim().split(/\s+/).map(Number) : [color.x, color.y, color.z];
}

function applyAccent(key, optIn, manual, write) {
    if (!manual) return;
    const target = prop(optIn) && shared.resonantMusic.accent;
    const base = colorParts(manual);
    const to = target ? colorParts(target) : base;
    let blend = transitions[key];
    if (!blend && !target) return;
    const differs = !blend || to.some((value, i) => value !== blend.to[i]);
    if (differs) {
        blend = {from: blend ? blend.current : base, to, current: base, start: engine.runtime};
        transitions[key] = blend;
    }
    const t = clamp((engine.runtime - blend.start) / 0.5, 0, 1);
    blend.current = to.map((value, i) => blend.from[i] + (value - blend.from[i]) * t);
    write(new Vec3(...blend.current));
    if (t === 1 && !target) delete transitions[key];
}

function applyBloom() {
    const base = settings.resonant_bloom_strength;
    const intensity = shared.resonantMusic.pulse;
    const boost = prop('route') === 'bloom' && intensity > 0 && settings.resonant_bloom_enabled;
    if (base !== undefined && (boost || bloomApplied)) {
        thisScene[bloomStrengthProperty] = boost ? Math.min(10, base + intensity * 0.7) : base;
        bloomApplied = Boolean(boost);
    }
    applyAccent('bloom', 'glow_color', settings.resonant_bloom_tint, color => thisScene.bloomtint = color);
}

export function destroy() {
    if (bloomApplied) {
        thisScene[bloomStrengthProperty] = settings.resonant_bloom_strength;
    }
}

export function update() {
    const dt = clamp(Number(engine.frametime) || 0, 0, 0.25);
    const beat = updateAudio(dt);
    const show = active() && Boolean(prop('panel') || prop('replace_quotes'))
        && !(shared.resonantDynamic && shared.resonantDynamic.hidden);
    shared.resonantMusic = {
        accent: enabled && (playing() || state === MediaPlaybackEvent.PLAYBACK_PAUSED) ? accent : null,
        replaceQuotes: show && prop('replace_quotes'),
        pulse: prop('bass') ? pulse * prop('amount') : 0,
        title: enabled ? title : '',
        artist: enabled ? artist : '',
        position: enabled ? currentPosition() : 0,
        duration: enabled ? duration : 0,
        playing: enabled && playing(),
        paused: enabled && state === MediaPlaybackEvent.PLAYBACK_PAUSED
    };

    applyBloom();
    for (const [key, base] of [
        ['Local clock', 'resonant_clock_color'],
        ['Flip clock', 'resonant_flip_clock_text_color']
    ]) {
        applyAccent(key, 'clock_color', settings[base], color => {
            for (const layer of clockLayers) {
                if (layer.name.startsWith(prefix + key)) layer.color = color;
            }
        });
    }

    const particles = layers.particles;
    applyAccent('particles', 'particle_color', settings.resonant_dust_tint, color => {
        particles.instance.colorn = color;
        if (dust) dust.instance.colorn = color;
    });
    if (prop('particles')) {
        if (!particles.visible) {
            particles.visible = true;
            particles.play();
        }
        particles.instance.speed = 0.25 + 0.75 * clamp(bands[1] * prop('velocity'), 0, 1);
        const glow = clamp(bands[2] * prop('glow'), 0, 1);
        particles.instance.alpha = 0.25 + 0.45 * glow;
        particles.instance.size = 1 + 0.35 * glow;
        const count = Math.floor(12 * clamp(beat * prop('burst'), 0, 1));
        if (count > 0 && typeof particles.emitParticles === 'function') particles.emitParticles(count);
    } else if (particles.visible) {
        particles.stop();
        particles.visible = false;
    }
    if (show || layers.title.visible) layoutPanel(show);
    return shared.resonantMusic.pulse > 0 && prop('route') !== 'bloom';
}
