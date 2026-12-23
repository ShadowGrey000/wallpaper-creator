'use strict';

function kitProperties(source) {
	const props = {};
	for (const key of Object.keys(source)) {
		if (key.startsWith('resonant_')) props[key.slice(9)] = source[key];
	}
	return props;
}

const MAX_SAMPLES = 24;
const trailModel = engine.registerAsset('models/resonant_kit/resonant_cursor_trail.json', true);
const dotModel = engine.registerAsset('models/resonant_kit/resonant_cursor.json', true);

let enabled = false;
let dots = false;
let length = 0.32;
let widthSetting = 16;
let opacity = 1;
let colorMode = 'solid';
let startColor = [0.38, 0.91, 1];
let endColor = [0.96, 0.36, 0.78];
let hueSpeed = 0.35;
let reducedMotion = false;
let customArtEnabled = false;

const segments = [];
const samples = [];
let wasInside = false;
let lastCursor = null;

function parseColor(value, fallback) {
	if (typeof value === 'string') {
		const parts = value.trim().split(/\s+/).map(Number);
		if (parts.length === 3 && parts.every(Number.isFinite)) return parts;
	} else if (value && Number.isFinite(value.x) && Number.isFinite(value.y) && Number.isFinite(value.z)) {
		return [value.x, value.y, value.z];
	}
	return fallback;
}

function hsvToRgb(h, s, v) {
	const hh = ((h % 1) + 1) % 1;
	const i = Math.floor(hh * 6);
	const f = hh * 6 - i;
	const p = v * (1 - s);
	const q = v * (1 - f * s);
	const t = v * (1 - (1 - f) * s);
	switch (i % 6) {
		case 0: return [v, t, p];
		case 1: return [q, v, p];
		case 2: return [p, v, t];
		case 3: return [p, q, v];
		case 4: return [t, p, v];
		default: return [v, p, q];
	}
}

function sampleColor(ageRatio, now) {
	const t = Math.max(0, Math.min(1, ageRatio));
	if (colorMode === 'gradient') {
		return new Vec3(
			startColor[0] + (endColor[0] - startColor[0]) * t,
			startColor[1] + (endColor[1] - startColor[1]) * t,
			startColor[2] + (endColor[2] - startColor[2]) * t
		);
	}
	if (colorMode === 'rainbow') {
		const cycle = reducedMotion ? 0 : now * hueSpeed;
		const rgb = hsvToRgb(cycle + t * 0.85, 0.88, 1.0);
		return new Vec3(rgb[0], rgb[1], rgb[2]);
	}
	return new Vec3(startColor[0], startColor[1], startColor[2]);
}

function clearSamples() {
	samples.length = 0;
	lastCursor = null;
	for (const segment of segments) {
		segment.visible = false;
	}
}

function createTrail() {
	for (let i = 0; i < MAX_SAMPLES; i++) {
		const segment = thisScene.createLayer(dots ? dotModel : trailModel, IScene.BEFORE);
		if (!segment) break;
		segment.visible = false;
		segment.parallaxDepth = new Vec2(0, 0);
		segment.color = new Vec3(startColor[0], startColor[1], startColor[2]);
		segments.push(segment);
	}
}

function applySettings(props) {
	if ('show_cursor' in props) enabled = Boolean(props.show_cursor);
	if ('cursor_trail_length' in props) length = Math.max(0.05, Number(props.cursor_trail_length) || 0.32);
	if ('cursor_trail_width' in props) widthSetting = Math.max(2, Number(props.cursor_trail_width) || 16);
	if ('cursor_trail_opacity' in props) opacity = Math.max(0, Math.min(1, Number(props.cursor_trail_opacity) || 0));
	if ('cursor_trail_color_mode' in props) colorMode = props.cursor_trail_color_mode || 'solid';
	if ('cursor_color' in props) startColor = parseColor(props.cursor_color, startColor);
	if ('cursor_trail_color_end' in props) endColor = parseColor(props.cursor_trail_color_end, endColor);
	if ('cursor_trail_hue_speed' in props) hueSpeed = Math.max(0.05, Number(props.cursor_trail_hue_speed) || 0.35);
	if ('reduced_motion' in props) reducedMotion = Boolean(props.reduced_motion);
	if ('cursor_art_enabled' in props) customArtEnabled = Boolean(props.cursor_art_enabled);
	if ('cursor_trail_style' in props && dots !== (props.cursor_trail_style === 'dots')) {
		dots = props.cursor_trail_style === 'dots';
		clearSamples();
		for (const segment of segments) thisScene.destroyLayer(segment);
		segments.length = 0;
	}
}

export function init() {
	applySettings(kitProperties(engine.userProperties));
	return 0;
}

export function applyUserProperties(changed) {
	applySettings(kitProperties(changed));
}

export function update() {
	const router = shared.resonantCursor;
	const fallbackActive = Boolean(customArtEnabled && router && router.artFallback);
	if ((!enabled && !fallbackActive) || (enabled && opacity <= 0 && !fallbackActive)) {
		clearSamples();
		wasInside = false;
		return 0;
	}

	const screen = engine.screenResolution;
	const hasInput = typeof input !== 'undefined' && input && input.cursorScreenPosition && input.cursorWorldPosition;
	if (!hasInput) {
		clearSamples();
		wasInside = false;
		return 0;
	}
	const position = input.cursorScreenPosition;
	const inside = Number.isFinite(position.x) && Number.isFinite(position.y)
		&& position.x >= 0 && position.y >= 0 && position.x < screen.x && position.y < screen.y;

	if (!inside) {
		clearSamples();
		wasInside = false;
		return 0;
	}

	const cursor = input.cursorWorldPosition;
	if (!Number.isFinite(cursor.x) || !Number.isFinite(cursor.y)) {
		clearSamples();
		wasInside = false;
		return 0;
	}

	const now = Number(engine.runtime) || 0;
	const elapsed = Number(engine.frametime) || 0;
	const distance = lastCursor ? Math.hypot(cursor.x - lastCursor.x, cursor.y - lastCursor.y) : 0;

	// Clear samples on re-entry, long frame stalls, or cross-screen teleports so no line spans the screen.
	if (!wasInside || !lastCursor || elapsed > 0.18 || distance > engine.canvasSize.x * 0.45) {
		clearSamples();
	}
	wasInside = true;

	thisLayer.origin = new Vec3(cursor.x, cursor.y, 0);
	const headScale = widthSetting / 16;
	if (thisLayer.scale.x !== headScale) thisLayer.scale = new Vec3(headScale, headScale, 1);

	if (!enabled) {
		// Fallback cursor layer for missing/invalid custom cursor artwork (06.05).
		thisLayer.color = new Vec3(startColor[0], startColor[1], startColor[2]);
		lastCursor = { x: cursor.x, y: cursor.y };
		return 0.85;
	}

	if (segments.length === 0) {
		createTrail();
	}

	if (!lastCursor || distance >= 0.75) {
		samples.unshift({ x: cursor.x, y: cursor.y, time: now });
		if (samples.length > MAX_SAMPLES) {
			samples.length = MAX_SAMPLES;
		}
	}
	lastCursor = { x: cursor.x, y: cursor.y };

	// Prune expired samples by age so stopping fades the trail completely.
	while (samples.length > 0 && now - samples[samples.length - 1].time >= length) {
		samples.pop();
	}

	if (shared.resonantCursor) {
		shared.resonantCursor.trailSampleCount = samples.length;
	}

	let anyVisible = false;
	for (let i = 0; i < segments.length; i++) {
		const segment = segments[i];
		if (i + 1 >= samples.length) {
			segment.visible = false;
			continue;
		}
		const a = samples[i];
		const b = samples[i + 1];
		const age = Math.max(0, now - b.time);
		const ageRatio = Math.min(1, age / length);
		const remaining = 1 - ageRatio;
		const dx = a.x - b.x;
		const dy = a.y - b.y;
		const span = Math.hypot(dx, dy);

		if (remaining <= 0.01 || span < 0.5) {
			segment.visible = false;
			continue;
		}

		anyVisible = true;
		const width = widthSetting * (0.18 + 0.82 * remaining);
		segment.visible = true;
		segment.origin = new Vec3((a.x + b.x) / 2, (a.y + b.y) / 2, 0);
		if (dots) {
			const size = width / 16;
			segment.scale = new Vec3(size, size, 1);
		} else {
			segment.angles = new Vec3(0, 0, Math.atan2(dy, dx) * 180 / Math.PI);
			segment.scale = new Vec3((span + width * 0.9) / 64, width / 16, 1);
		}
		segment.color = sampleColor(ageRatio, now);
		segment.alpha = 0.95 * remaining * remaining * opacity;
	}

	thisLayer.color = sampleColor(0, now);
	if (customArtEnabled && !(router && router.artFallback)) {
		return 0;
	}
	const headAge = samples.length > 0 ? Math.max(0, now - samples[0].time) : length;
	const headRem = Math.max(0, 1 - headAge / length);
	return (anyVisible || headRem > 0.02) ? 0.85 * headRem * opacity : 0;
}
