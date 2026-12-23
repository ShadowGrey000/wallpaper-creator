'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

process.env.TZ = 'America/New_York';
const root = path.dirname(process.argv[2]);
const read = file => JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const metadata = read(process.argv[2]);
const props = Object.fromEntries(Object.entries(metadata.general.properties).map(([k, v]) => [k, v.value]));
const scene = read(path.join(root, metadata.file));
const layer = name => scene.objects.find(o => o.name === 'Resonant Kit - ' + name);
const exportsOf = (binding, thisLayer, extra) => {
    assert.ok(binding.script && !binding.script.includes('/*CLOCK_'));
    const names = [...binding.script.matchAll(/export function (\w+)\(/g)].map(match => match[1]);
    const code = binding.script.replace(/export function /g, 'function ') +
        '\nObject.assign(exports, {' + names.join(',') + '});';
    const context = {engine, shared, thisLayer, thisScene: {getLayer: () => grid}, Date: TestDate, Vec3, Vec4,
        exports: {}, ...extra};
    vm.runInNewContext(code, context);
    if (context.exports.init) context.exports.init();
    return context.exports;
};
const set = (key, value) => { props['resonant_' + key] = value; };
const state = time => {
    ms = typeof time === 'number' ? time : Date.parse(time);
    engine.runtime += 1;
    delete shared.resonantKitTimeSource;
};
let ms = Date.parse('2026-01-01T08:30:00Z');
class TestDate extends Date {
    constructor(...args) { super(...(args.length ? args : [ms])); }
    static now() { return ms; }
}
class Vec3 {
    constructor(x, y, z) { Object.assign(this, {x, y, z}); }
}
class Vec4 extends Vec3 {
    constructor(x, y, z, w) { super(x, y, z); this.w = w; }
}
const shared = {};
const engine = {runtime: 0, canvasSize: {x: 2560, y: 1440}, screenResolution: {x: 2560, y: 1440},
    userProperties: props, registerAsset() {}};
const grid = {origin: {x: 140, y: 200}, size: {x: 280, y: 80}, scale: {x: 1, y: 1}, visible: true};
function uniform(name, key) {
    return exportsOf(layer(name).effects[0].passes[0].constantshadervalues[key], {}).update;
}
function text(name, thisLayer = {}, extra = {}) {
    return exportsOf(layer(name).text, thisLayer, extra);
}
function approx(actual, expected) {
    assert.ok(Math.abs(actual - expected) < 1e-8, actual + ' != ' + expected);
}

assert.ok(fs.existsSync(path.join(root, 'shaders/resonant_kit/effects/clock_face.frag')));
assert.ok(fs.existsSync(path.join(root, 'shaders/resonant_kit/effects/clock_motion.frag')));
assert.equal(props.resonant_local_events_rows, '');

set('analog_clock_enabled', false);
const dial = {};
const dialLayout = exportsOf(layer('Analog clock face').visible, dial);
assert.equal(dialLayout.update(), false);
set('analog_clock_enabled', true);
assert.equal(dialLayout.update(), true);
const start = dial.origin;
set('analog_clock_scale', 150);
dialLayout.update();
assert.equal(dial.origin.x, start.x);
assert.ok(dial.scale.x > 1);
engine.screenResolution = {x: 720, y: 1280};
dialLayout.update();
assert.equal(dial.origin.x, engine.canvasSize.x / 2);
const analog = uniform('Analog clock face', 'dial');
approx(analog().x, 3.5 / 12);
approx(analog().y, 0.5);
set('analog_clock_smooth', true);
state('2026-01-01T08:30:00.500Z');
approx(analog().z, 0.5 / 60);
set('reduced_motion', true);
assert.equal(analog().z, 0);
set('reduced_motion', false);
set('clock_24h', false);
state('2026-01-01T11:30:00Z');
const circular = uniform('Circular clock face', 'dial');
approx(circular().x, 6.5 / 12);
approx(circular().y, 0.5);
set('clock_24h', true);
approx(circular().x, 6.5 / 24);

const clock = text('Local clock');
const motionEffect = layer('Local clock').effects.find(e => e.name === 'Clock Motion');
const motion = exportsOf(motionEffect.passes[0].constantshadervalues.motion, {});
set('clock_digits', 'arabic');
set('clock_separator', 'line');
set('clock_seconds', true);
set('clock_digit_motion', 'roll');
clock.applyUserProperties(props);
state('2026-01-02T04:59:59Z');
assert.equal(clock.update(), '\u202d٢٣|٥٩|٥٩\u202c');
ms += 1000;
engine.runtime += 0.1;
assert.equal(clock.update(), '\u202d٠٠|٠٠|٠٠\u202c');
assert.deepEqual([motion.update().x, motion.update().y], [1, 0]);
for (const [mode, n] of [['slide', 2], ['fade', 3], ['glitch', 4], ['instant', 0]]) {
    set('clock_digit_motion', mode);
    assert.equal(motion.update().x, n);
}
set('reduced_motion', true);
assert.equal(motion.update().y, 1);
set('clock_seconds', false);
clock.applyUserProperties(props);
assert.equal(clock.update(), '\u202d٠٠|٠٠\u202c');
clock.cursorClick();
assert.equal(shared.resonantKitStopwatchStartedAt, ms);
assert.ok(!clock.update().includes('|'));
clock.cursorClick();
assert.equal(shared.resonantKitStopwatchStartedAt, null);
set('clock_digits', 'western');

set('world_clocks_enabled', true);
set('world_clocks_cities', 'New York|America/New_York|UTC-05:00;Tokyo|Asia/Tokyo;Missing|Invalid/Zone;Fixed|UTC-05:00');
const world = text('World clocks readout');
state('2026-03-08T06:59:00Z');
assert.match(world.update(), /New York  01:59/);
assert.match(world.update(), /Tokyo  15:59/);
state('2026-03-08T07:00:00Z');
assert.match(world.update(), /New York  03:00/);
assert.match(world.update(), /Tokyo  16:00/);
assert.match(world.update(), /Fixed  02:00 · UTC-05:00 fixed/);
assert.match(world.update(), /Missing  Time zone unavailable/);
const fallback = text('World clocks readout', {}, {Intl: undefined});
assert.match(fallback.update(), /New York  02:00 · UTC-05:00 fixed/);

set('pomodoro_enabled', true);
const timer = text('Pomodoro readout');
const run = text('Pomodoro primary button');
const skip = text('Pomodoro skip button');
const reset = text('Pomodoro reset button');
const began = Date.parse('2026-01-01T12:00Z');
state(began);
assert.equal(timer.update(), 'Work  25:00');
run.cursorClick();
state(began + 1497000);
run.cursorClick();
assert.match(timer.update(), /00:03 · Paused/);
state(began + 1507000);
assert.match(timer.update(), /00:03 · Paused/);
run.cursorClick();
state(began + 1510000);
assert.match(timer.update(), /00:00 · Complete/);
timer.update();
assert.equal(shared.resonantPomodoro.completed, 1);
assert.equal(run.update(), 'Next');
run.cursorClick();
assert.equal(timer.update(), 'Short break  05:00');
assert.equal(run.update(), 'Start');
skip.cursorClick();
assert.equal(timer.update(), 'Work  25:00');
reset.cursorClick();
assert.equal(timer.update(), 'Work  25:00');
assert.equal(shared.resonantPomodoro.completed, 0);

set('countdown_enabled', true);
set('countdown_zone', 'America/New_York');
set('countdown_target', '2026-03-08 02:30');
const countdown = text('Countdown readout');
state('2026-03-08T06:00:00Z');
assert.match(countdown.update(), /unavailable/);
set('countdown_target', '2026-11-01 01:30');
countdown.applyUserProperties();
state('2026-11-01T05:29:59Z');
assert.match(countdown.update(), /00:00:01/);
state('2026-11-01T06:35:00Z');
assert.match(countdown.update(), /Time is up/);
set('countdown_show_zero', false);
countdown.applyUserProperties();
assert.equal(countdown.update(), '');

const progress = uniform('Day and year progress rings', 'dial');
state('2024-02-29T17:00:00Z');
approx(progress().x, 0.5);
approx(progress().y, (59 * 24 + 12) / (366 * 24 - 0));
state('2026-03-08T16:00:00Z');
approx(progress().x, 11 / 23);
state('2027-01-01T05:00:00Z');
approx(progress().x, 0);
approx(progress().y, 0);

set('local_events_enabled', true);
set('local_events_rows', '2024-02-29|One|#ff0011;02-29|Two|#00aaff');
shared.resonantKitCalendarView = {year: 2024, month: 1};
const calendar = text('Calendar days', grid);
calendar.update();
const cells = shared.resonantCalendarGrid;
const leap = cells.cells.find(c => c.key === '2024-02-29');
const marker = {};
const first = exportsOf(layer('Calendar event marker 29-1').visible, marker);
const second = exportsOf(layer('Calendar event marker 29-2').visible, {});
assert.equal(first.update(), true);
assert.equal(second.update(), true);
assert.ok(marker.color.x > 0.9);
calendar.cursorClick({worldPosition:{x: (leap.column + 0.5) * 40, y: 240 - (leap.row + 0.5) * 80 / cells.rows}});
const events = text('Calendar event list');
assert.match(events.update(), /One\n• Two/);
shared.resonantKitCalendarView.month = 2;
calendar.update();
assert.equal(events.update(), '');
assert.equal(first.update(), false);
shared.resonantKitCalendarView.year = 2025;
shared.resonantKitCalendarView.month = 1;
calendar.update();
assert.ok(!shared.resonantCalendarGrid.cells.some(c => c.gregDay === 29));
assert.equal(first.update(), false);
set('local_events_rows', '');
assert.equal(second.update(), false);
console.log('04.02–04.09 generated scene runtime, disabled state, boundaries and missing data passed.');
