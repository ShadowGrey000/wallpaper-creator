'use strict';

function kitProperties(source) {
	const props = {};
	for (const key of Object.keys(source)) {
		if (key.startsWith('resonant_')) props[key.slice(9)] = source[key];
	}
	return props;
}

let enabled = false;
let artName = '';
let size = 48;
let opacity = 0.9;
let hotspotX = 0.5;
let hotspotY = 0.5;
let presence = 0;

function apply(p) {
	if ('cursor_art_enabled' in p) enabled = Boolean(p.cursor_art_enabled);
	if ('cursor_art_name' in p) artName = String(p.cursor_art_name || '').trim();
	if ('cursor_art_size' in p) size = Math.max(16, Math.min(192, Number(p.cursor_art_size) || 48));
	if ('cursor_art_opacity' in p) opacity = Math.max(0, Math.min(1, Number(p.cursor_art_opacity) || 0));
	if ('cursor_art_hotspot_x' in p) hotspotX = Math.max(0, Math.min(1, Number(p.cursor_art_hotspot_x) || 0));
	if ('cursor_art_hotspot_y' in p) hotspotY = Math.max(0, Math.min(1, Number(p.cursor_art_hotspot_y) || 0));
}

function hasValidArtwork() {
	if (!artName) return false;
	if (thisLayer && thisLayer.size && (thisLayer.size.x <= 0 || thisLayer.size.y <= 0)) return false;
	if (shared.resonantCursor && shared.resonantCursor.artInvalid === true) return false;
	return true;
}

export function init() {
	apply(kitProperties(engine.userProperties));
	return 0;
}

export function applyUserProperties(changed) {
	apply(kitProperties(changed));
}

export function update() {
	const router = shared.resonantCursor || (shared.resonantCursor = {});
	if (!enabled) {
		router.artFallback = false;
		presence = 0;
		return 0;
	}
	if (!hasValidArtwork()) {
		router.artFallback = true;
		presence = 0;
		return 0;
	}
	router.artFallback = false;

	if (shared.resonantDynamic && shared.resonantDynamic.hidden) {
		return 0;
	}

	const hasInput = typeof input !== 'undefined' && input && input.cursorWorldPosition;
	const screen = engine.screenResolution;
	const dt = Math.max(0, Math.min(0.1, Number(engine.frametime) || 0));
	let inside = false;
	let cursor = null;

	if (hasInput) {
		cursor = input.cursorWorldPosition;
		if (cursor && Number.isFinite(cursor.x) && Number.isFinite(cursor.y)) {
			inside = true;
			if (input.cursorScreenPosition && screen && screen.x > 0 && screen.y > 0) {
				const sp = input.cursorScreenPosition;
				if (!Number.isFinite(sp.x) || !Number.isFinite(sp.y) || sp.x < 0 || sp.y < 0 || sp.x >= screen.x || sp.y >= screen.y) {
					inside = false;
				}
			}
		}
	}

	if (inside && cursor) {
		presence = Math.min(1, presence + dt / 0.06);
		const scale = size / 64;
		thisLayer.scale = new Vec3(scale, scale, 1);
		// Align hotspot (hx, hy) where (0,0)=top-left and (1,1)=bottom-right with pointer world position.
		const ox = cursor.x - (hotspotX - 0.5) * size;
		const oy = cursor.y - (0.5 - hotspotY) * size;
		thisLayer.origin = new Vec3(ox, oy, 0);
	} else {
		presence = Math.max(0, presence - dt / 0.16);
		if (presence <= 0.001) presence = 0;
	}

	return opacity * presence;
}
