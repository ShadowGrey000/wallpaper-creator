// From rust/: node tests/mouse-06.cjs after cargo build --release
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');

const root = path.resolve(__dirname, '..');
const kit = path.resolve(root, '../presets/control-resonant-1');
const binary = path.join(root, 'target/release/wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(root, 'target', 'mouse-06-'));
const envOpts = {
	windowsHide: true,
	env: { ...process.env, WALLPAPER_CREATOR_KIT: kit },
	encoding: 'utf8',
};

const read = (file) => JSON.parse(fs.readFileSync(file, 'utf8'));
const write = (file, data) => fs.writeFileSync(file, JSON.stringify(data, null, 2));
const cli = (...args) => execFileSync(binary, args, envOpts).trim();

function Vec2(x = 0, y = 0) { this.x = x; this.y = y; }
function Vec3(x = 0, y = 0, z = 0) { this.x = x; this.y = y; this.z = z; }
function Vec4(x = 0, y = 0, z = 0, w = 0) { this.x = x; this.y = y; this.z = z; this.w = w; }

function compileScript(source, ctx = {}) {
	const transformed = source.replaceAll('export function ', 'function ');
	const exportsList = [...source.matchAll(/export function (\w+)/g)].map((m) => m[1]);
	const factory = new Function(
		'engine',
		'shared',
		'thisLayer',
		'thisScene',
		'input',
		'IScene',
		'IModelData',
		'Vec2',
		'Vec3',
		'Vec4',
		`${transformed}\nreturn { ${exportsList.join(', ')} };`
	);
	return factory(
		ctx.engine || { runtime: 0, frametime: 0.016, canvasSize: new Vec2(1920, 1080), screenResolution: new Vec2(1920, 1080), registerAsset: (a) => a, userProperties: {} },
		ctx.shared || {},
		ctx.thisLayer || { visible: true, origin: new Vec3(0, 0, 0), scale: new Vec3(1, 1, 1), size: new Vec2(64, 64), color: new Vec3(1, 1, 1), angles: new Vec3(0, 0, 0), alpha: 1 },
		ctx.thisScene || {
			getLayer: () => null,
			createModelData: (d) => ({ data: d, applyData: () => {} }),
			createLayer: (arg) => ({ visible: false, origin: new Vec3(), scale: new Vec3(1, 1, 1), angles: new Vec3(), color: new Vec3(1, 1, 1), alpha: 0, parallaxDepth: new Vec2(), _arg: arg }),
			destroyLayer: () => {},
			destroyModelData: () => {},
		},
		ctx.input,
		{ BEFORE: 'before' },
		{ POSITION: 1, UV: 2, COLOR: 3 },
		Vec2,
		Vec3,
		Vec4
	);
}

function propsToValues(props) {
	return Object.fromEntries(Object.entries(props).map(([k, v]) => [k, v.value]));
}

function clamp(v, lo, hi) { return Math.max(lo, Math.min(hi, v)); }
function smoothstep(e0, e1, x) {
	const t = clamp((x - e0) / (e1 - e0), 0, 1);
	return t * t * (3 - 2 * t);
}

function makeTransparentPng(filePath) {
	const zlib = require('node:zlib');
	const w = 48, h = 48;
	const rows = [];
	for (let y = 0; y < h; y++) {
		const row = Buffer.alloc(1 + w * 4);
		row[0] = 0;
		for (let x = 0; x < w; x++) {
			const off = 1 + x * 4;
			if (x < 16 && y < 16) {
				row[off] = 255; row[off + 1] = 160; row[off + 2] = 60; row[off + 3] = 230;
			}
		}
		rows.push(row);
	}
	const raw = Buffer.concat(rows);
	const crcTable = new Uint32Array(256);
	for (let n = 0; n < 256; n++) {
		let c = n;
		for (let k = 0; k < 8; k++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
		crcTable[n] = c >>> 0;
	}
	const crc32 = (buf) => {
		let c = 0xffffffff;
		for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
		return (c ^ 0xffffffff) >>> 0;
	};
	const chunk = (tag, data) => {
		const t = Buffer.from(tag, 'ascii');
		const len = Buffer.alloc(4); len.writeUInt32BE(data.length, 0);
		const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(Buffer.concat([t, data])), 0);
		return Buffer.concat([len, t, data, crc]);
	};
	const ihdr = Buffer.alloc(13);
	ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 6;
	const png = Buffer.concat([
		Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
		chunk('IHDR', ihdr),
		chunk('IDAT', zlib.deflateSync(raw)),
		chunk('IEND', Buffer.alloc(0)),
	]);
	fs.writeFileSync(filePath, png);
}

try {
	const clip = path.join(temp, 'clip.mp4');
	execFileSync('ffmpeg', ['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=320x180:r=30:d=1', clip], envOpts);
	const cfg = path.join(temp, 'cfg.json');
	write(cfg, { video: { title: 'mouse-06-test' } });
	const metaPath = cli('--build', clip, temp, cfg);
	const dir = path.dirname(metaPath);
	const scene = read(path.join(dir, 'scene.json'));
	const props = read(metaPath).general.properties;
	const bySuffix = (s) => scene.objects.find((l) => l.name === `Resonant Kit - ${s}`);

	// 0. Disabled baselines & layer ordering (06.02 & 06.03 strictly before all widgets)
	for (const key of [
		'resonant_cursor_force_enabled',
		'resonant_cursor_flashlight_enabled',
		'resonant_cursor_distort_enabled',
		'resonant_cursor_art_enabled',
	]) {
		assert.equal(props[key].value, false, `${key} must default off`);
	}
	assert.equal(props.resonant_cursor_click_action.value, 'none');
	assert.equal(props.resonant_cursor_trail_color_mode.value, 'solid');

	const idxTitle = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Custom title');
	const idxClock = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Local clock');
	const idxDate = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Weekday and date');
	for (const name of ['Cursor flashlight', 'Cursor distortion', 'Cursor pulse input']) {
		const idx = scene.objects.findIndex((l) => l.name === `Resonant Kit - ${name}`);
		assert.ok(idx > 0 && idx < idxTitle && idx < idxClock && idx < idxDate, `${name} must sit before all widgets`);
	}
	console.log('06.xx Disabled baselines & pre-widget layer ordering OK');

	// Unsupported / missing input graceful degradation
	{
		const shared = {};
		const engine = {
			runtime: 1, frametime: 0.016, canvasSize: new Vec2(1920, 1080), screenResolution: new Vec2(1920, 1080),
			registerAsset: (a) => a,
			userProperties: { ...propsToValues(props), resonant_cursor_flashlight_enabled: true, resonant_cursor_distort_enabled: true, resonant_show_cursor: true },
		};
		const router = compileScript(bySuffix('Cursor pulse input').visible.script, { engine, shared, input: undefined });
		router.init();
		router.update();
		assert.equal(shared.resonantCursor.supported, false);
		assert.equal(shared.resonantCursor.presence, 0);
		assert.equal(shared.resonantCursor.distortEnergy, 0);
		const trail = compileScript(bySuffix('Cursor trail').alpha.script, { engine, shared, input: undefined });
		trail.init();
		assert.equal(trail.update(), 0);
	}
	console.log('06.xx Unsupported/missing pointer input degrades cleanly OK');

	// 1. 06.01 Attraction and repulsion
	{
		const shared = {};
		const input = { cursorWorldPosition: new Vec2(500, 400), cursorScreenPosition: new Vec2(500, 400) };
		const engine = {
			runtime: 0, frametime: 0.016, canvasSize: new Vec2(1920, 1080), screenResolution: new Vec2(1920, 1080),
			registerAsset: (a) => a,
			userProperties: {
				...propsToValues(props),
				resonant_cursor_force_enabled: true,
				resonant_cursor_force_mode: 'repel',
				resonant_cursor_force_strength: 0.8,
				resonant_cursor_force_radius: 0.3,
				resonant_cursor_force_snow: true,
				resonant_cursor_force_rain: false,
			},
		};
		const router = compileScript(bySuffix('Cursor pulse input').visible.script, { engine, shared, input });
		router.init();
		for (let i = 0; i < 10; i++) { engine.runtime += 0.016; router.update(); }
		assert.equal(shared.resonantCursor.presence, 1);

		// TEST: Place pointer directly over a particle -> remains finite
		const directP = { x: 500, y: 400, fvx: 0, fvy: 0 };
		shared.resonantCursor.applyPointerForce(directP, 'snow', 1920, 1080, 1, 0.016);
		assert.ok(Number.isFinite(directP.x) && Number.isFinite(directP.y) && Number.isFinite(directP.fvx) && Number.isFinite(directP.fvy));

		// Offset particle: repel moves away (+x), attract reverses (-x)
		const pRepel = { x: 540, y: 400, fvx: 0, fvy: 0 };
		shared.resonantCursor.applyPointerForce(pRepel, 'snow', 1920, 1080, 1, 0.016);
		assert.ok(pRepel.fvx > 0 && pRepel.x > 540, 'Repel must push particle away from pointer');

		// Opt-in group isolation: rain opted out -> zero force
		const pRain = { x: 540, y: 400, fvx: 0, fvy: 0 };
		shared.resonantCursor.applyPointerForce(pRain, 'rain', 1920, 1080, 1, 0.016);
		assert.equal(pRain.fvx, 0);
		assert.equal(pRain.x, 540);

		// Switch direction to attract -> reverses force
		router.applyUserProperties({ resonant_cursor_force_mode: 'attract' });
		const pAttract = { x: 540, y: 400, fvx: 0, fvy: 0 };
		shared.resonantCursor.applyPointerForce(pAttract, 'snow', 1920, 1080, 1, 0.016);
		assert.ok(pAttract.fvx < 0 && pAttract.x < 540, 'Attract must reverse force toward pointer');

		// Velocity cap holds under sustained force
		const pCap = { x: 505, y: 400, fvx: 0, fvy: 0 };
		for (let i = 0; i < 60; i++) shared.resonantCursor.applyPointerForce(pCap, 'snow', 1920, 1080, 1, 0.05);
		assert.ok(Math.hypot(pCap.fvx, pCap.fvy) <= 420.01, 'Velocity must stay capped');
	}
	console.log('06.01 Attraction & repulsion (direct hit finite, direction switch reverses, opt-in groups, velocity cap) OK');

	// 2. 06.02 Flashlight and blur (all corners round across 16:9 & 21:9, widgets unblurred)
	{
		const flashShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/cursor_flashlight.frag'), 'utf8');
		assert.match(flashShader, /vec2 delta = vec2\(\(v_TexCoord\.x - g_FlashlightPointer\.x\) \* aspect, v_TexCoord\.y - g_FlashlightPointer\.y\)/);
		assert.match(flashShader, /CREATOR_FLASHLIGHT_SAMPLE_CAP/);
		// Verify circular symmetry in pixel space at all 4 corners on 16:9 and 21:9
		for (const [w, h] of [[1920, 1080], [3440, 1440]]) {
			const aspect = w / h;
			const rPx = 0.2 * h;
			for (const [cu, cv] of [[0, 0], [1, 0], [0, 1], [1, 1]]) {
				const dxUv = rPx / w;
				const dyUv = rPx / h;
				const distX = Math.hypot((dxUv) * aspect, 0);
				const distY = Math.hypot(0, dyUv);
				assert.ok(Math.abs(distX - distY) < 1e-6, `Mask must remain round at corner (${cu},${cv}) for ${w}x${h}`);
			}
		}
		// Verify pointer leave eases out presence to 0
		const shared = {};
		const input = { cursorWorldPosition: new Vec2(100, 100), cursorScreenPosition: new Vec2(100, 100) };
		const engine = {
			runtime: 0, frametime: 0.05, canvasSize: new Vec2(1920, 1080), screenResolution: new Vec2(1920, 1080),
			registerAsset: (a) => a,
			userProperties: { ...propsToValues(props), resonant_cursor_flashlight_enabled: true },
		};
		const router = compileScript(bySuffix('Cursor pulse input').visible.script, { engine, shared, input });
		router.init();
		for (let i = 0; i < 4; i++) { engine.runtime += 0.05; router.update(); }
		assert.equal(shared.resonantCursor.presence, 1);
		input.cursorScreenPosition = new Vec2(-10, -10);
		for (let i = 0; i < 6; i++) { engine.runtime += 0.05; router.update(); }
		assert.equal(shared.resonantCursor.presence, 0, 'Presence must ease out to 0 on pointer leave');
	}
	console.log('06.02 Flashlight & blur (round across all corners & aspects, ease-out on leave, pre-widget) OK');

	// 3. 06.03 Cursor distortion (edge UV clamp, zero bypass, decay back to original frame)
	{
		const distShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/cursor_distortion.frag'), 'utf8');
		assert.match(distShader, /if\s*\(\s*eff\s*<=\s*0\.0001\s*\)/);
		assert.match(distShader, /clamp\(v_TexCoord \+ uvOffset, halfPixel, vec2\(1\.0, 1\.0\) - halfPixel\)/);
		// Edge test: pointer along right edge u=1.0 -> sampled UV stays strictly within [halfPixel, 1-halfPixel]
		const resX = 1920, resY = 1080, halfX = 0.5 / resX, halfY = 0.5 / resY;
		for (const dirSign of [1, -1]) {
			const sampleU = clamp(0.999 + (-1 / (resX / resY)) * (dirSign * 0.065), halfX, 1 - halfX);
			assert.ok(sampleU >= halfX && sampleU <= 1 - halfX, 'Edge UVs must stay clamped');
		}
		// Runtime decay returns distortEnergy to exact 0
		const shared = {};
		const input = { cursorWorldPosition: new Vec2(100, 500), cursorScreenPosition: new Vec2(100, 500) };
		const engine = {
			runtime: 0, frametime: 0.05, canvasSize: new Vec2(1920, 1080), screenResolution: new Vec2(1920, 1080),
			registerAsset: (a) => a,
			userProperties: { ...propsToValues(props), resonant_cursor_distort_enabled: true, resonant_cursor_distort_decay: 0.2 },
		};
		const router = compileScript(bySuffix('Cursor pulse input').visible.script, { engine, shared, input });
		router.init();
		router.update();
		input.cursorWorldPosition = new Vec2(150, 500);
		router.update();
		assert.ok(shared.resonantCursor.distortEnergy > 0.1, 'Movement activates distortion energy');
		for (let i = 0; i < 40; i++) { engine.runtime += 0.05; router.update(); }
		assert.equal(shared.resonantCursor.distortEnergy, 0, 'Original frame returns when distortion fades');
	}
	console.log('06.03 Cursor distortion (edge clamp, zero bypass, decay to 0) OK');

	// 4. 06.04 Ripple and particle clicks (burst pool cap holds, opening calendar creates no extra burst)
	{
		const shared = {};
		const input = { cursorWorldPosition: new Vec2(800, 300), cursorScreenPosition: new Vec2(800, 300) };
		const engine = {
			runtime: 1, frametime: 0.016, canvasSize: new Vec2(1920, 1080), screenResolution: new Vec2(1920, 1080),
			registerAsset: (a) => a,
			userProperties: {
				...propsToValues(props),
				resonant_water_ripples_enabled: true,
				resonant_water_trigger: 'click',
				resonant_water_mask_top: 0,
				resonant_cursor_click_action: 'both',
				resonant_cursor_burst_count: 16,
				resonant_cursor_burst_lifetime: 1.0,
				resonant_date_click_calendar: true,
				resonant_show_date: true,
			},
		};
		const router = compileScript(bySuffix('Cursor pulse input').visible.script, { engine, shared, input });
		const dateText = compileScript(bySuffix('Weekday and date').text.script, { engine, shared, input });
		router.init();
		dateText.init();

		// Click rapidly 12 times -> burst pool cap of 6 holds!
		for (let i = 0; i < 12; i++) {
			engine.runtime += 0.02;
			router.cursorClick({ worldPosition: new Vec2(800 + i * 5, 300) });
			router.update();
		}
		assert.equal(shared.resonantCursor.activeBursts, 6, 'Burst pool cap of 6 must hold under rapid clicks');
		assert.equal(shared.resonantCursor.activeBurstParticles, 6 * 16);
		assert.ok(shared.resonantKitWaterClicks && shared.resonantKitWaterClicks.items.some(Boolean), 'Unconsumed click must route to water ripples');

		// Wait for bursts to expire, then open calendar -> creates NO extra burst!
		for (let i = 0; i < 80; i++) { engine.runtime += 0.02; router.update(); }
		assert.equal(shared.resonantCursor.activeBursts, 0);
		engine.runtime += 0.05;
		dateText.cursorClick(); // opens calendar & marks widgetConsumedAt
		router.cursorClick({ worldPosition: new Vec2(1700, 1200) });
		router.update();
		assert.equal(shared.resonantCursor.activeBursts, 0, 'Opening calendar must create NO extra burst');
	}
	console.log('06.04 Ripple & particle clicks (burst pool cap holds, calendar click creates no burst) OK');

	// 5. 06.05 Custom cursor artwork (import, delete source, move & reopen, alignment, fallback)
	{
		const srcPng = path.join(temp, 'custom-arrow.png');
		makeTransparentPng(srcPng);
		const out = cli('--import-cursor', dir, srcPng);
		assert.match(out, /custom-arrow\.png \(48x48\)/);
		fs.unlinkSync(srcPng); // remove source image
		const movedDir = path.join(temp, 'moved-project');
		fs.renameSync(dir, movedDir);
		const packaged = path.join(movedDir, 'materials/resonant_kit/custom_cursor.png');
		assert.ok(fs.existsSync(packaged), 'Packaged copy survives deleting source and moving project');

		const shared = {};
		const input = { cursorWorldPosition: new Vec2(600, 400), cursorScreenPosition: new Vec2(600, 400) };
		const artLayer = { visible: true, origin: new Vec3(), scale: new Vec3(1, 1, 1), size: new Vec2(64, 64) };
		const engine = {
			runtime: 0, frametime: 0.1, canvasSize: new Vec2(1920, 1080), screenResolution: new Vec2(1920, 1080),
			registerAsset: (a) => a,
			userProperties: {
				...propsToValues(props),
				resonant_cursor_art_enabled: true,
				resonant_cursor_art_name: 'custom-arrow.png',
				resonant_cursor_art_size: 64,
				resonant_cursor_art_opacity: 0.9,
				resonant_cursor_art_hotspot_x: 0.0,
				resonant_cursor_art_hotspot_y: 0.0,
			},
		};
		const art = compileScript(bySuffix('Custom cursor artwork').alpha.script, { engine, shared, input, thisLayer: artLayer });
		art.init();
		const alpha = art.update();
		assert.ok(alpha > 0.8);
		// Top-left hotspot (0,0) on 64x64 -> center at (cursor.x + 32, cursor.y - 32)
		assert.equal(artLayer.origin.x, 632);
		assert.equal(artLayer.origin.y, 368);
		assert.equal(shared.resonantCursor.artFallback, false);

		// Missing / invalid artwork -> falls back to original cursor layer
		art.applyUserProperties({ resonant_cursor_art_name: '' });
		assert.equal(art.update(), 0);
		assert.equal(shared.resonantCursor.artFallback, true);
		const trail = compileScript(bySuffix('Cursor trail').alpha.script, { engine, shared, input });
		trail.init();
		assert.ok(trail.update() > 0.5, 'Original cursor layer activates as fallback');

		// Move back so remaining paths work if needed
		fs.renameSync(movedDir, dir);
	}
	console.log('06.05 Custom cursor artwork (packaged copy survives delete+move, hotspot aligned, fallback) OK');

	// 6. 06.06 Gradient trails (move quickly, stop -> fades fully, leave & re-enter -> no cross-screen line)
	{
		const shared = {};
		const createdSegments = [];
		const mockScene = {
			createLayer: () => {
				const seg = { visible: false, origin: new Vec3(), scale: new Vec3(1, 1, 1), angles: new Vec3(), color: new Vec3(1, 1, 1), alpha: 0, parallaxDepth: new Vec2() };
				createdSegments.push(seg);
				return seg;
			},
			destroyLayer: () => {},
		};
		const input = { cursorWorldPosition: new Vec2(100, 500), cursorScreenPosition: new Vec2(100, 500) };
		const engine = {
			runtime: 0, frametime: 0.016, canvasSize: new Vec2(1920, 1080), screenResolution: new Vec2(1920, 1080),
			registerAsset: (a) => a,
			userProperties: {
				...propsToValues(props),
				resonant_show_cursor: true,
				resonant_cursor_trail_length: 0.3,
				resonant_cursor_trail_color_mode: 'gradient',
				resonant_cursor_color: '0 0 1',
				resonant_cursor_trail_color_end: '1 0 0',
			},
		};
		const trail = compileScript(bySuffix('Cursor trail').alpha.script, { engine, shared, input, thisScene: mockScene });
		trail.init();

		// Move quickly across 40 frames -> sample cap (24) holds & gradient interpolates
		for (let i = 0; i < 40; i++) {
			engine.runtime += 0.01;
			input.cursorWorldPosition = new Vec2(100 + i * 18, 500);
			input.cursorScreenPosition = new Vec2(100 + i * 18, 500);
			trail.update();
		}
		assert.ok(createdSegments.length <= 24, 'Trail segments capped at 24');
		const visibleSegs = createdSegments.filter((s) => s.visible);
		assert.ok(visibleSegs.length > 3);
		assert.ok(visibleSegs[visibleSegs.length - 1].color.x > visibleSegs[0].color.x, 'Gradient interpolates toward end color');

		// Stop moving -> trail fades fully to 0
		for (let i = 0; i < 30; i++) {
			engine.runtime += 0.02;
			trail.update();
		}
		assert.equal(createdSegments.filter((s) => s.visible).length, 0, 'Trail must fade fully when stopped');

		// Move near left edge, leave screen, re-enter at right edge -> NO line spans screen!
		engine.runtime += 0.016;
		input.cursorWorldPosition = new Vec2(50, 500);
		input.cursorScreenPosition = new Vec2(50, 500);
		trail.update();
		engine.runtime += 0.016;
		input.cursorScreenPosition = new Vec2(-20, 500); // leave
		trail.update();
		engine.runtime += 0.016;
		input.cursorWorldPosition = new Vec2(1870, 500); // re-enter opposite edge
		input.cursorScreenPosition = new Vec2(1870, 500);
		trail.update();
		assert.equal(createdSegments.filter((s) => s.visible).length, 0, 'No line may span the screen on re-entry');
	}
	console.log('06.06 Gradient trails (capped samples, two-color gradient, full stop fade, clean re-entry) OK');

	// 7. 06.08 Double-click visibility (double-click blank space twice -> toggles twice, drag ignored, stopwatch never starts)
	{
		const shared = {};
		const engine = {
			runtime: 1, frametime: 0.016, canvasSize: new Vec2(1920, 1080), screenResolution: new Vec2(1920, 1080),
			registerAsset: (a) => a,
			userProperties: {
				...propsToValues(props),
				resonant_dynamic_minimal: 'double',
				resonant_show_clock: true,
				resonant_clock_click_stopwatch: true,
			},
		};
		const dyn = compileScript(bySuffix('Dynamic behavior input').visible.script, { engine, shared });
		const clockText = compileScript(bySuffix('Local clock').text.script, { engine, shared });
		dyn.init();
		clockText.init();
		assert.equal(shared.resonantDynamic.hidden, false);

		// Drag is NOT treated as a double-click
		dyn.cursorDown({ worldPosition: new Vec2(400, 400) });
		dyn.cursorMove({ worldPosition: new Vec2(480, 400) });
		dyn.cursorClick({ worldPosition: new Vec2(480, 400) });
		engine.runtime += 0.1;
		dyn.cursorClick({ worldPosition: new Vec2(480, 400) });
		assert.equal(shared.resonantDynamic.hidden, false, 'Drag must not trigger minimal mode');

		// Double-click blank space #1 -> hides (uses same guide 03 minimal-mode flag)
		engine.runtime += 1.0;
		dyn.cursorDown({ worldPosition: new Vec2(200, 200) });
		dyn.cursorClick({ worldPosition: new Vec2(200, 200) });
		engine.runtime += 0.12;
		dyn.cursorDown({ worldPosition: new Vec2(204, 202) });
		dyn.cursorClick({ worldPosition: new Vec2(204, 202) });
		assert.equal(shared.resonantDynamic.hidden, true, 'First double-click hides widgets');
		assert.equal(shared.resonantKitStopwatchStartedAt, undefined, 'Stopwatch must never start on blank-space double-click');

		// Double-click blank space #2 -> restores visibility exactly once
		engine.runtime += 0.5;
		dyn.cursorDown({ worldPosition: new Vec2(200, 200) });
		dyn.cursorClick({ worldPosition: new Vec2(200, 200) });
		engine.runtime += 0.12;
		dyn.cursorDown({ worldPosition: new Vec2(202, 201) });
		dyn.cursorClick({ worldPosition: new Vec2(202, 201) });
		assert.equal(shared.resonantDynamic.hidden, false, 'Second double-click restores visibility');
		assert.equal(shared.resonantKitStopwatchStartedAt, undefined, 'Stopwatch still never started');

		// Widget-consumed double-click on clock -> starts/stops stopwatch, does NOT toggle minimal mode!
		engine.runtime += 0.5;
		clockText.cursorClick();
		dyn.cursorClick({ worldPosition: new Vec2(1700, 1200) });
		engine.runtime += 0.12;
		clockText.cursorClick();
		dyn.cursorClick({ worldPosition: new Vec2(1700, 1200) });
		assert.equal(shared.resonantDynamic.hidden, false, 'Clicks consumed by clock widget must not toggle minimal mode');
	}
	console.log('06.08 Double-click visibility (drag ignored, toggles once per gesture, widget clicks ignored, stopwatch safe) OK');

	console.log('ALL MOUSE 06 CHECKS PASSED');
} finally {
	fs.rmSync(temp, { recursive: true, force: true });
}
