'use strict';

const names = ['Album cover', 'Album placeholder', 'Now playing', 'Now playing artist', 'Nocturne quote', 'Nocturne card'];
let layers;
let playing = false;
let enabled = true;
let cover = false;
let title = '';
let artist = '';
let opacity = 0;

export function mediaStatusChanged(event) {
    enabled = event.enabled;
    if (!enabled) {
        playing = false;
        cover = false;
        title = artist = '';
    }
}

export function mediaPlaybackChanged(event) {
    playing = event.state === MediaPlaybackEvent.PLAYBACK_PLAYING;
    if (event.state === MediaPlaybackEvent.PLAYBACK_STOPPED) {
        title = artist = '';
    }
}

export function mediaPropertiesChanged(event) {
    const clean = value => String(value || '').replace(/\s+/g, ' ').trim().slice(0, 130);
    title = clean(event.title);
    artist = clean(event.artist);
}

export function mediaThumbnailChanged(event) {
    if (event.hasThumbnail || playing || opacity === 0) cover = Boolean(event.hasThumbnail);
}

export function init() {
    layers = names.map(name => thisScene.getLayer('Resonant Kit - ' + name));
    return update();
}

export function update() {
    const props = engine.userProperties;
    const goal = enabled && playing && props.resonant_music_panel ? 1 : 0;
    const dt = Math.min(0.1, Math.max(0, engine.frametime || 0));
    const rate = dt / 0.45;
    opacity = props.resonant_reduced_motion ? goal
        : opacity + Math.max(-rate, Math.min(rate, goal - opacity));
    if (!goal && opacity === 0) cover = false;
    const canvas = engine.canvasSize;
    const screen = engine.screenResolution;
    const fill = Math.max(screen.x / canvas.x, screen.y / canvas.y) || 1;
    const w = Math.min(canvas.x, screen.x / fill);
    const h = Math.min(canvas.y, screen.y / fill);
    const s = Math.min(1, w / 544, h / 420);
    const x = (canvas.x - w) / 2 + 38 * s;
    const y = (canvas.y - h) / 2 + 99 * s;
    const put = (index, dx, dy, alpha) => {
        const layer = layers[index];
        layer.origin = new Vec3(x + dx * s, y + dy * s, 0);
        layer.scale = new Vec3(s, s, 1);
        layer.alpha = alpha;
        layer.visible = alpha > 0;
    };
    put(5, 226, 0, 0.86);
    put(0, 50, 0, cover ? opacity : 0);
    put(1, 50, 0, cover ? 0 : opacity);
    if (goal) {
        if (layers[2].text !== (title || 'Unknown track')) layers[2].text = title || 'Unknown track';
        if (layers[3].text !== (artist || 'Unknown artist')) layers[3].text = artist || 'Unknown artist';
    }
    if (layers[4].text !== props.resonant_nocturne_quote) layers[4].text = props.resonant_nocturne_quote;
    for (const [i, dx, dy, alpha, width, height] of [
        [2, 107, 17, opacity, 321, 27], [3, 107, -17, opacity, 321, 25],
        [4, 20, 0, 1 - opacity, 406, 86],
    ]) {
        put(i, dx, dy, alpha);
        const bounds = layers[i].size;
        const factor = bounds ? Math.min(s, width * s / Math.max(1, bounds.x),
            height * s / Math.max(1, bounds.y)) : s;
        layers[i].scale = new Vec3(factor, factor, 1);
    }
    return false;
}
