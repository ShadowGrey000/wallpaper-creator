'use strict';

const day = 1440;
const fallbackTint = [1, 1, 1];
const props = {};
const state = {
    hidden: false, pointer: null, radius: 0, smart: false, idle: 0,
    tint: null, exposure: 1, saturation: 1, warmth: 0, ceiling: 2, desaturate: 0,
    gradeActive: false, seasonal: {}
};
let anchors = [];
let styles = new Map();
let schedule = [];
let pool = [];
let seasons = [];
let randomName;
let idleLevel = 0;
let lastClick = -Infinity;
let lastClickPoint;
let downPoint = null;
let dragged = false;
let lastActivity;
let updateKey;
let sunset;
let nightStart;
let nightEnd;

function setting(key, fallback) {
    const value = props['resonant_dynamic_' + key];
    return value === undefined ? fallback : value;
}

function time(text) {
    const match = /^(\d{2}):(\d{2})$/.exec(text);
    if (!match || Number(match[1]) >= 24 || Number(match[2]) >= 60) return null;
    return Number(match[1]) * 60 + Number(match[2]);
}

function wrap(value) {
    return (value % day + day) % day;
}

function rows(value) {
    return String(value || '').split(';').map(row => row.trim()).filter(Boolean);
}

function entries(value) {
    return rows(value).map(row => row.split('=').map(part => part.trim()))
        .filter(parts => parts.length === 2 && parts.every(Boolean));
}

function numeric(text, low, high) {
    return /^[-+]?(?:\d+(?:\.\d*)?|\.\d+)$/.test(text)
        && Number(text) >= low && Number(text) <= high;
}

function tint(value) {
    const color = typeof value === 'string'
        ? value.trim().split(/\s+/).map(Number) : value ? [value.x, value.y, value.z] : [];
    return color.length === 3 && color.every(channel => channel >= 0 && channel <= 1)
        ? color : fallbackTint;
}

function loadDefinitions() {
    const points = new Map();
    for (const [phase, fallback] of [['dawn', '06:00'], ['noon', '12:00'], ['dusk', '19:00'], ['night', '23:00']]) {
        const minute = time(setting(phase + '_time', fallback));
        if (minute !== null) points.set(minute, {
            minute, ev: setting(phase + '_ev', 0), tint: tint(setting(phase + '_tint', '1 1 1'))
        });
    }
    anchors = Array.from(points.values()).sort((a, b) => a.minute - b.minute);
    styles = new Map();
    for (const [name, definition] of entries(setting('styles', ''))) {
        const parts = definition.split('/').map(part => part.trim());
        if (parts.length !== 3) continue;
        const channels = parts[0].split(/\s+/);
        if (channels.length !== 3 || !channels.every(channel => numeric(channel, 0, 1))
            || !numeric(parts[1], -3, 3) || !numeric(parts[2], 0, 2)) continue;
        styles.set(name, { tint: channels.map(Number), ev: Number(parts[1]), saturation: Number(parts[2]) });
    }
    const slots = new Map();
    for (const [start, name] of entries(setting('schedule', ''))) {
        const minute = time(start);
        if (minute !== null && !slots.has(minute)) slots.set(minute, name);
    }
    schedule = Array.from(slots).sort((a, b) => a[0] - b[0]);
    pool = Array.from(new Set(rows(setting('pool', '')).filter(name => styles.has(name))));
    sunset = time(setting('sunset', '18:30'));
    nightStart = time(setting('night_start', '22:00'));
    nightEnd = time(setting('night_end', '06:00'));
    seasons = [];
    for (const [key, emitter] of [
        ['snow', 'snow_enabled'], ['petals', 'petal'], ['fireflies', 'fireflies_enabled'], ['leaves', 'leaf']
    ]) {
        const range = /^(0[1-9]|1[0-2])-(0[1-9]|1[0-2])$/.exec(setting(key + '_months', ''));
        if (range) seasons.push([Number(range[1]), Number(range[2]), emitter]);
    }
}

function updateAppearance(now) {
    const minute = now.getHours() * 60 + now.getMinutes() + now.getSeconds() / 60
        + now.getMilliseconds() / 60000;
    const month = now.getMonth() + 1;
    const last = schedule[schedule.length - 1];
    let slot;
    if (setting('themes', false) && last) {
        slot = last;
        for (const candidate of schedule) {
            if (candidate[0] > minute) break;
            slot = candidate;
        }
    }
    // A scheduled slot takes precedence. A missing slot reference restores the saved scene grade.
    const style = slot ? styles.get(slot[1]) : setting('random', false) ? styles.get(randomName) : null;
    const color = style ? style.tint.slice() : fallbackTint.slice();
    let ev = style ? style.ev : 0;
    state.saturation = style ? style.saturation : 1;
    if (setting('cycle', false) && anchors.length) {
        let next = anchors.findIndex(anchor => anchor.minute > minute);
        if (next < 0) next = 0;
        const after = anchors[next];
        const before = anchors[(next + anchors.length - 1) % anchors.length];
        const span = wrap(after.minute - before.minute);
        const t = span ? wrap(minute - before.minute) / span : 0;
        ev += before.ev + (after.ev - before.ev) * t;
        for (let i = 0; i < 3; i++) color[i] *= before.tint[i] + (after.tint[i] - before.tint[i]) * t;
    }
    state.tint = new Vec3(color[0], color[1], color[2]);
    state.exposure = Math.pow(2, ev);
    const golden = setting('golden', false) && sunset !== null;
    const distance = golden ? Math.min(wrap(minute - sunset), wrap(sunset - minute)) : Infinity;
    const phase = Math.max(0, 1 - distance / setting('golden_minutes', 45));
    state.warmth = phase * phase * (3 - 2 * phase) * setting('golden_strength', 0.45);
    const night = setting('night', false) && nightStart !== null && nightEnd !== null
        && wrap(minute - nightStart) < wrap(nightEnd - nightStart);
    state.ceiling = night ? setting('night_cap', 0.6) : 2;
    state.desaturate = night ? setting('night_desaturate', 0.28) : 0;
    state.gradeActive = night || state.warmth > 0 || state.saturation !== 1 || ev !== 0
        || color.some(channel => channel !== 1);
    state.seasonal = {};
    if (!setting('seasonal', false)) return;
    for (const [start, end, emitter] of seasons) {
        if ((month - start + 12) % 12 > (end - start + 12) % 12) continue;
        if (emitter === 'leaf' || emitter === 'petal') state.seasonal.foliage = emitter;
        else state.seasonal[emitter] = true;
    }
}

export function applyUserProperties(changed) {
    if (!Object.keys(changed).some(key => key.startsWith('resonant_dynamic_'))) return;
    const gesture = setting('minimal', 'off');
    Object.assign(props, changed);
    loadDefinitions();
    if (gesture !== setting('minimal', 'off')) {
        lastClick = -Infinity;
        state.hidden = false;
    }
    state.smart = setting('smart', false);
    state.radius = setting('radius', 80);
    updateKey = undefined;
}

export function init() {
    shared.resonantDynamic = state;
    lastActivity = engine.runtime;
    applyUserProperties(engine.userProperties);
    if (setting('random', false) && pool.length) {
        randomName = pool[Math.floor(Math.random() * pool.length)];
    }
    return update();
}

export function update() {
    // Use local calendar fields anew each frame. Wall-clock jumps never drive fade progress.
    if (setting('cycle', false) || setting('golden', false) || setting('night', false)
        || setting('themes', false) || setting('random', false) || setting('seasonal', false)
        || updateKey === undefined) {
        const now = new Date();
        const key = now.getTime() + '/' + now.getTimezoneOffset();
        if (updateKey !== key) {
            updateKey = key;
            updateAppearance(now);
        }
    }
    const idle = setting('idle', false);
    if (!idle) lastActivity = engine.runtime;
    const target = idle && !state.hidden && !engine.userProperties.resonant_reduced_motion
        && engine.runtime - lastActivity >= setting('idle_seconds', 10)
        ? 1 : 0;
    const step = Math.max(0, Math.min(engine.frametime, 0.1)) / setting('idle_fade', 1);
    idleLevel += Math.max(-step, Math.min(step, target - idleLevel));
    state.idle = idleLevel * setting('idle_strength', 0.35);
    return idle || state.smart || setting('minimal', 'off') !== 'off';
}

function activity(event) {
    lastActivity = engine.runtime;
    state.pointer = event.worldPosition || null;
}

export function cursorEnter(event) { activity(event); }
export function cursorMove(event) {
    activity(event);
    if (shared.resonantCursor) shared.resonantCursor.widgetConsumedAt = -Infinity;
    const point = state.pointer;
    if (downPoint && point && Math.hypot(point.x - downPoint.x, point.y - downPoint.y) > 12) {
        dragged = true;
    }
}
export function cursorDown(event) {
    activity(event);
    downPoint = state.pointer ? { x: state.pointer.x, y: state.pointer.y } : null;
    dragged = false;
}
export function cursorUp() {
    downPoint = null;
}
export function cursorLeave() {
    lastActivity = engine.runtime;
    state.pointer = null;
    downPoint = null;
    dragged = false;
}

function widgetConsumed(event) {
    if (event && event.consumed) return true;
    if (engine.userProperties && engine.userProperties.resonant_widget_edit_mode) return true;
    const drag = shared.resonantKitWidgetDrag;
    if (drag && drag.activeKey) return true;
    const router = shared.resonantCursor;
    if (router && typeof router.isWidgetConsumed === 'function' && router.isWidgetConsumed(event)) return true;
    if (router && Number.isFinite(router.widgetConsumedAt) && Math.abs(engine.runtime - router.widgetConsumedAt) <= 0.001) return true;
    return false;
}

export function cursorClick(event) {
    activity(event);
    const point = state.pointer;
    const wasDrag = dragged || (downPoint && point && Math.hypot(point.x - downPoint.x, point.y - downPoint.y) > 12);
    downPoint = null;
    dragged = false;
    if (wasDrag || widgetConsumed(event)) {
        lastClick = -Infinity;
        return;
    }
    const gesture = setting('minimal', 'off');
    if (gesture === 'off') return;
    if (gesture === 'click') {
        state.hidden = !state.hidden;
        return;
    }
    const now = engine.runtime;
    if (point && lastClickPoint && now - lastClick <= 0.35
        && Math.hypot(point.x - lastClickPoint.x, point.y - lastClickPoint.y) <= 24) {
        state.hidden = !state.hidden;
        lastClick = -Infinity;
    } else {
        lastClick = now;
        lastClickPoint = point;
    }
}
