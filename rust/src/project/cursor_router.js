'use strict';

const burstMaterial = engine.registerAsset('materials/resonant_kit/resonant_cursor_burst.json', true);
const MAX_BURSTS = 6;
const MAX_BURST_PARTICLES = 192;
const STRIDE = 9; // x, y, z, u, v, r, g, b, a
const DRAG_THRESHOLD = 12;

const props = {};
const bursts = new Array(MAX_BURSTS).fill(null);
let nextBurstSlot = 0;
let burstModel = null;
let burstLayer = null;
let burstVertices = null;
let burstDrawn = 0;

let downPoint = null;
let dragged = false;
let lastWorld = null;
let pointerInside = false;
let presence = 0;
let distortEnergy = 0;
let lastClickStamp = -Infinity;
let lastWaterStamp = -Infinity;
let burstSeed = 1337;

function setting(key, fallback) {
	const value = props['resonant_' + key];
	return value === undefined ? fallback : value;
}

function clamp(v, lo, hi) {
	return Math.max(lo, Math.min(hi, v));
}

function colorParts(value, fallback) {
	if (typeof value === 'string') {
		const parts = value.trim().split(/\s+/).map(Number);
		if (parts.length === 3 && parts.every(Number.isFinite)) return parts;
	} else if (value && Number.isFinite(value.x) && Number.isFinite(value.y) && Number.isFinite(value.z)) {
		return [value.x, value.y, value.z];
	}
	return fallback;
}

function nextRand() {
	burstSeed = (Math.imul(burstSeed, 1664525) + 1013904223) >>> 0;
	return burstSeed / 4294967296;
}

function ensureShared() {
	if (!shared.resonantCursor) {
		shared.resonantCursor = {
			supported: true,
			inside: false,
			presence: 0,
			world: null,
			u: 0.5,
			v: 0.5,
			aspect: 16 / 9,
			distortEnergy: 0,
			widgetConsumedAt: -Infinity,
			artFallback: false,
			activeBursts: 0,
			activeBurstParticles: 0,
			applyPointerForce: applyPointerForce,
			markWidgetConsumed: markWidgetConsumed,
			isWidgetConsumed: isWidgetConsumed,
		};
	} else {
		shared.resonantCursor.applyPointerForce = applyPointerForce;
		shared.resonantCursor.markWidgetConsumed = markWidgetConsumed;
		shared.resonantCursor.isWidgetConsumed = isWidgetConsumed;
	}
	return shared.resonantCursor;
}

function markWidgetConsumed(time) {
	const state = ensureShared();
	state.widgetConsumedAt = Number.isFinite(time) ? time : (Number(engine.runtime) || 0);
}

function isWidgetConsumed(event) {
	if (event && event.consumed) return true;
	if (setting('widget_edit_mode', false)) return true;
	const drag = shared.resonantKitWidgetDrag;
	if (drag && drag.activeKey) return true;
	const state = ensureShared();
	const now = Number(engine.runtime) || 0;
	return Number.isFinite(state.widgetConsumedAt) && Math.abs(now - state.widgetConsumedAt) <= 0.001;
}

function worldToUv(world, canvas) {
	let u = world.x / canvas.x;
	let v = 1 - world.y / canvas.y;
	const cam = shared.resonantKitCameraTransform;
	if (cam && !cam.frozen && Number.isFinite(cam.scale) && cam.scale > 0 && cam.scale < 1) {
		u = (u - 0.5) * cam.scale + 0.5 + (Number(cam.panX) || 0);
		v = (v - 0.5) * cam.scale + 0.5 + (Number(cam.panY) || 0);
	}
	return { u: clamp(u, 0, 1), v: clamp(v, 0, 1) };
}

function applyPointerForce(p, groupKey, width, height, unit, dt) {
	if (!p || !Number.isFinite(dt) || dt <= 0) return;
	const damping = Math.max(0.5, Number(setting('cursor_force_damping', 4.0)) || 4.0);
	const enabled = Boolean(setting('cursor_force_enabled', false)) && Boolean(setting('cursor_force_' + groupKey, false));
	const state = ensureShared();

	if (!Number.isFinite(p.fvx)) p.fvx = 0;
	if (!Number.isFinite(p.fvy)) p.fvy = 0;

	if (enabled && state.world && state.presence > 0.001 && width > 0 && height > 0) {
		const radiusNorm = clamp(Number(setting('cursor_force_radius', 0.22)) || 0.22, 0.05, 0.6);
		const radiusPx = Math.max(1, radiusNorm * Math.min(width, height));
		const minDist = Math.max(8 * unit, radiusPx * 0.06);
		const dx = state.world.x - p.x;
		const dy = state.world.y - p.y;
		const dist = Math.hypot(dx, dy);

		if (dist < radiusPx) {
			const t = 1 - dist / radiusPx;
			const falloff = t * t * (3 - 2 * t) * state.presence;
			const strength = clamp(Number(setting('cursor_force_strength', 0.45)) || 0, 0, 1);
			const sign = setting('cursor_force_mode', 'repel') === 'attract' ? 1 : -1;
			if (dist > 1e-4) {
				const nx = dx / dist;
				const ny = dy / dist;
				const scaleDist = minDist / Math.max(dist, minDist);
				const accel = sign * strength * 1800 * unit * falloff * scaleDist;
				p.fvx += nx * accel * dt;
				p.fvy += ny * accel * dt;
			}
		}
	}

	const damp = Math.exp(-damping * dt);
	p.fvx *= damp;
	p.fvy *= damp;

	const maxSpeed = Math.max(60, Number(setting('cursor_force_max_speed', 420)) || 420) * unit;
	const speed = Math.hypot(p.fvx, p.fvy);
	if (speed > maxSpeed && speed > 1e-6) {
		p.fvx = (p.fvx / speed) * maxSpeed;
		p.fvy = (p.fvy / speed) * maxSpeed;
	}
	if (!Number.isFinite(p.fvx) || !Number.isFinite(p.fvy)) {
		p.fvx = 0;
		p.fvy = 0;
	}
	if (Math.abs(p.fvx) < 0.05) p.fvx = 0;
	if (Math.abs(p.fvy) < 0.05) p.fvy = 0;
	p.x += p.fvx * dt;
	p.y += p.fvy * dt;
}

function pushWaterRipple(world, canvas) {
	const now = Number(engine.runtime) || 0;
	if (Math.abs(now - lastWaterStamp) <= 0.001) return;
	const u = world.x / canvas.x;
	const v = 1 - world.y / canvas.y;
	const left = Number(setting('water_mask_left', 0)) || 0;
	const right = Number(setting('water_mask_right', 100)) || 100;
	const top = Number(setting('water_mask_top', 55)) || 55;
	const bottom = Number(setting('water_mask_bottom', 100)) || 100;
	const minX = clamp(Math.min(left, right) / 100, 0, 1);
	const maxX = clamp(Math.max(left, right) / 100, 0, 1);
	const minY = clamp(Math.min(top, bottom) / 100, 0, 1);
	const maxY = clamp(Math.max(top, bottom) / 100, 0, 1);
	if (u < minX || u > maxX || v < minY || v > maxY) return;
	if (!shared.resonantKitWaterClicks) {
		shared.resonantKitWaterClicks = { items: [null, null, null, null], next: 0 };
	}
	const ring = shared.resonantKitWaterClicks;
	ring.items[ring.next] = { u, v, time: now };
	ring.next = (ring.next + 1) % 4;
	lastWaterStamp = now;
}

function spawnBurst(world, unit) {
	const count = clamp(Math.round(Number(setting('cursor_burst_count', 14)) || 14), 4, 32);
	const spread = clamp(Number(setting('cursor_burst_spread', 180)) || 180, 40, 480) * unit;
	const lifetime = clamp(Number(setting('cursor_burst_lifetime', 0.75)) || 0.75, 0.2, 2.5);
	const tint = colorParts(setting('cursor_color', '0.38 0.91 1'), [0.38, 0.91, 1]);
	const particles = [];
	for (let i = 0; i < count; i++) {
		const angle = (i / count) * Math.PI * 2 + (nextRand() - 0.5) * 0.45;
		const speed = spread * (0.45 + 0.55 * nextRand());
		particles.push({
			x: world.x,
			y: world.y,
			vx: Math.cos(angle) * speed,
			vy: Math.sin(angle) * speed,
			fvx: 0,
			fvy: 0,
			size: (3.2 + nextRand() * 3.8) * unit,
		});
	}
	bursts[nextBurstSlot] = { age: 0, lifetime, tint, particles };
	nextBurstSlot = (nextBurstSlot + 1) % MAX_BURSTS;
}

function ensureBurstMesh() {
	if (burstLayer || typeof thisScene === 'undefined' || !thisScene.createModelData) return;
	const vertices = new Float32Array(MAX_BURST_PARTICLES * 4 * STRIDE);
	const indices = new Uint16Array(MAX_BURST_PARTICLES * 6);
	for (let i = 0; i < MAX_BURST_PARTICLES; i++) {
		const a = i * 4;
		indices.set([a, a + 1, a + 2, a + 2, a + 1, a + 3], i * 6);
	}
	const model = thisScene.createModelData({
		boundingBoxMins: new Vec3(-16384, -16384, -1),
		boundingBoxMaxs: new Vec3(32768, 32768, 1),
		shapes: [{
			vertexBuffer: vertices,
			vertexFormat: [IModelData.POSITION, IModelData.UV, IModelData.COLOR],
			indexBuffer: indices,
			isVertexBufferDynamic: true,
			material: burstMaterial
		}]
	});
	const layer = thisScene.createLayer({
		name: 'Cursor click bursts', model, origin: '0 0 0', visible: true, parallaxDepth: '0 0'
	}, IScene.BEFORE);
	if (!layer) {
		thisScene.destroyModelData(model);
		return;
	}
	burstVertices = vertices;
	burstModel = model;
	burstLayer = layer;
}

function releaseBurstMesh() {
	if (burstLayer && typeof thisScene !== 'undefined' && thisScene.destroyLayer) {
		thisScene.destroyLayer(burstLayer);
	}
	if (burstModel && typeof thisScene !== 'undefined' && thisScene.destroyModelData) {
		thisScene.destroyModelData(burstModel);
	}
	burstLayer = null;
	burstModel = null;
	burstVertices = null;
	burstDrawn = 0;
}

function writeQuad(buf, index, x, y, r, tint, alpha) {
	let off = index * 4 * STRIDE;
	for (let corner = 0; corner < 4; corner++) {
		const u = corner & 1;
		const v = corner >> 1;
		buf[off++] = x + (2 * u - 1) * r;
		buf[off++] = y + (2 * v - 1) * r;
		buf[off++] = 0;
		buf[off++] = u;
		buf[off++] = v;
		buf[off++] = tint[0];
		buf[off++] = tint[1];
		buf[off++] = tint[2];
		buf[off++] = alpha;
	}
}

function updateBursts(width, height, unit, dt) {
	const hidden = Boolean(shared.resonantDynamic && shared.resonantDynamic.hidden);
	let activeBursts = 0;
	let totalParticles = 0;
	for (let i = 0; i < MAX_BURSTS; i++) {
		const b = bursts[i];
		if (!b) continue;
		b.age += dt;
		if (b.age >= b.lifetime) {
			bursts[i] = null;
			continue;
		}
		activeBursts++;
		const drag = Math.exp(-2.2 * dt);
		for (let j = 0; j < b.particles.length; j++) {
			const p = b.particles[j];
			p.vx *= drag;
			p.vy *= drag;
			p.x += p.vx * dt;
			p.y += p.vy * dt;
			applyPointerForce(p, 'bursts', width, height, unit, dt);
		}
		totalParticles += b.particles.length;
	}
	const state = ensureShared();
	state.activeBursts = activeBursts;
	state.activeBurstParticles = Math.min(totalParticles, MAX_BURST_PARTICLES);

	if (activeBursts === 0 || hidden) {
		if (burstLayer && burstLayer.visible) {
			if (burstVertices) burstVertices.fill(0);
			burstLayer.visible = false;
			burstDrawn = 0;
		}
		return;
	}
	ensureBurstMesh();
	if (!burstLayer || !burstVertices || !burstModel) return;
	burstLayer.visible = true;
	let drawn = 0;
	for (let i = 0; i < MAX_BURSTS; i++) {
		const b = bursts[i];
		if (!b) continue;
		const life = 1 - b.age / b.lifetime;
		const alpha = clamp(life * life * 0.92, 0, 1);
		for (let j = 0; j < b.particles.length && drawn < MAX_BURST_PARTICLES; j++) {
			const p = b.particles[j];
			writeQuad(burstVertices, drawn++, p.x, p.y, p.size * (0.45 + 0.55 * life), b.tint, alpha);
		}
	}
	if (drawn < burstDrawn) {
		burstVertices.fill(0, drawn * 4 * STRIDE, burstDrawn * 4 * STRIDE);
	}
	burstDrawn = drawn;
	burstModel.applyData({ vertexBuffer: burstVertices });
}

function readPointer(canvas) {
	const hasInput = typeof input !== 'undefined' && input && input.cursorWorldPosition;
	const screen = engine.screenResolution;
	if (!hasInput) {
		return { supported: false, inside: false, world: null };
	}
	const world = input.cursorWorldPosition;
	if (!world || !Number.isFinite(world.x) || !Number.isFinite(world.y)) {
		return { supported: false, inside: false, world: null };
	}
	let inside = world.x >= 0 && world.y >= 0 && world.x <= canvas.x && world.y <= canvas.y;
	if (input.cursorScreenPosition && screen && screen.x > 0 && screen.y > 0) {
		const sp = input.cursorScreenPosition;
		if (!Number.isFinite(sp.x) || !Number.isFinite(sp.y) || sp.x < 0 || sp.y < 0 || sp.x >= screen.x || sp.y >= screen.y) {
			inside = false;
		}
	}
	return { supported: true, inside, world: inside ? { x: world.x, y: world.y } : null };
}

function anyInteractiveActive() {
	return Boolean(
		setting('cursor_click_pulse', false)
		|| setting('cursor_click_action', 'none') !== 'none'
		|| (setting('water_ripples_enabled', false) && setting('water_trigger', 'combined') !== 'periodic')
		|| setting('cursor_flashlight_enabled', false)
		|| setting('cursor_distort_enabled', false)
		|| setting('cursor_force_enabled', false)
		|| setting('cursor_art_enabled', false)
		|| setting('show_cursor', false)
	);
}

export function init() {
	Object.assign(props, engine.userProperties);
	ensureShared();
	return anyInteractiveActive();
}

export function applyUserProperties(changed) {
	Object.assign(props, changed);
	if ('resonant_cursor_click_action' in changed && setting('cursor_click_action', 'none') === 'none') {
		bursts.fill(null);
	}
	if ('resonant_cursor_click_pulse' in changed && !setting('cursor_click_pulse', false)) {
		delete shared.resonantKitCursorClick;
	}
	thisLayer.visible = anyInteractiveActive();
}

export function cursorEnter(event) {
	if (event && event.worldPosition && Number.isFinite(event.worldPosition.x) && Number.isFinite(event.worldPosition.y)) {
		pointerInside = true;
		lastWorld = { x: event.worldPosition.x, y: event.worldPosition.y };
	}
}

export function cursorLeave() {
	pointerInside = false;
	downPoint = null;
	dragged = false;
}

export function cursorDown(event) {
	if (!event || !event.worldPosition) return;
	downPoint = { x: event.worldPosition.x, y: event.worldPosition.y };
	dragged = false;
	if (isWidgetConsumed(event)) return;
	const now = Number(engine.runtime) || 0;
	if (setting('cursor_click_pulse', false)) {
		shared.resonantKitCursorClick = { x: downPoint.x, y: downPoint.y, time: now };
	}
}

export function cursorMove(event) {
	if (!event || !event.worldPosition) return;
	const pt = event.worldPosition;
	if (!Number.isFinite(pt.x) || !Number.isFinite(pt.y)) return;
	if (shared.resonantCursor) shared.resonantCursor.widgetConsumedAt = -Infinity;
	pointerInside = true;
	if (downPoint && Math.hypot(pt.x - downPoint.x, pt.y - downPoint.y) > DRAG_THRESHOLD) {
		dragged = true;
	}
	if (lastWorld) {
		const moved = Math.hypot(pt.x - lastWorld.x, pt.y - lastWorld.y);
		if (moved > 0.5 && setting('cursor_distort_enabled', false)) {
			distortEnergy = 1;
		}
	}
	lastWorld = { x: pt.x, y: pt.y };
}

export function cursorUp() {
	downPoint = null;
}

export function cursorClick(event) {
	const pt = event && event.worldPosition;
	const wasDrag = dragged || (downPoint && pt && Math.hypot(pt.x - downPoint.x, pt.y - downPoint.y) > DRAG_THRESHOLD);
	downPoint = null;
	dragged = false;
	if (wasDrag || !pt || !Number.isFinite(pt.x) || !Number.isFinite(pt.y)) return;
	if (isWidgetConsumed(event)) return;

	const now = Number(engine.runtime) || 0;
	if (Math.abs(now - lastClickStamp) <= 0.0005) return;
	lastClickStamp = now;

	const canvas = engine.canvasSize;
	if (!canvas || canvas.x <= 0 || canvas.y <= 0) return;
	const unit = Math.min(canvas.x, canvas.y) / 1080;

	const action = setting('cursor_click_action', 'none');
	const wantRipple = action === 'ripple' || action === 'both'
		|| (setting('water_ripples_enabled', false) && setting('water_trigger', 'combined') !== 'periodic');
	const wantBurst = action === 'burst' || action === 'both';

	if (wantRipple) {
		pushWaterRipple(pt, canvas);
	}
	if (wantBurst && !(shared.resonantDynamic && shared.resonantDynamic.hidden)) {
		spawnBurst(pt, unit);
	}
}

export function update() {
	const canvas = engine.canvasSize;
	if (!canvas || canvas.x <= 0 || canvas.y <= 0) return anyInteractiveActive();
	const dt = clamp(Number(engine.frametime) || 0, 0, 0.1);
	const state = ensureShared();
	state.aspect = canvas.x / canvas.y;

	const probed = readPointer(canvas);
	state.supported = probed.supported || pointerInside;

	let activeWorld = null;
	let inside = false;
	if (probed.supported) {
		inside = probed.inside;
		activeWorld = probed.world;
	} else if (pointerInside && lastWorld) {
		inside = lastWorld.x >= 0 && lastWorld.y >= 0 && lastWorld.x <= canvas.x && lastWorld.y <= canvas.y;
		activeWorld = inside ? lastWorld : null;
	}

	if (inside && activeWorld) {
		if (lastWorld) {
			const moved = Math.hypot(activeWorld.x - lastWorld.x, activeWorld.y - lastWorld.y);
			if (moved > 0.5 && setting('cursor_distort_enabled', false)) {
				distortEnergy = 1;
			}
		}
		lastWorld = { x: activeWorld.x, y: activeWorld.y };
		const uv = worldToUv(activeWorld, canvas);
		state.u = uv.u;
		state.v = uv.v;
		state.world = { x: activeWorld.x, y: activeWorld.y };
		state.inside = true;
		presence = Math.min(1, presence + dt / 0.08);
	} else {
		state.inside = false;
		presence = Math.max(0, presence - dt / 0.18);
		if (presence <= 0.001) {
			presence = 0;
			state.world = null;
		}
	}
	state.presence = presence;

	if (setting('cursor_distort_enabled', false)) {
		const decay = clamp(Number(setting('cursor_distort_decay', 0.65)) || 0.65, 0.1, 3.0);
		if (!inside) {
			distortEnergy *= Math.exp(-dt / Math.min(0.18, decay));
		} else {
			distortEnergy *= Math.exp(-dt / decay);
		}
		if (distortEnergy < 0.001) distortEnergy = 0;
	} else {
		distortEnergy = 0;
	}
	state.distortEnergy = distortEnergy * presence;

	const unit = Math.min(canvas.x, canvas.y) / 1080;
	updateBursts(canvas.x, canvas.y, unit, dt);

	return anyInteractiveActive();
}

export function destroy() {
	releaseBurstMesh();
}
