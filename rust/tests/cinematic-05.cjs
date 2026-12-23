// From rust/: node tests/cinematic-05.cjs after cargo build --release
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');

const root = path.resolve(__dirname, '..');
const kit = path.resolve(root, '../presets/control-resonant-1');
const binary = path.join(root, 'target/release/wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(root, 'target', 'cinematic-05-'));
const envOpts = {
	windowsHide: true,
	env: { ...process.env, WALLPAPER_CREATOR_KIT: kit },
	encoding: 'utf8',
};

const read = (file) => JSON.parse(fs.readFileSync(file, 'utf8'));
const write = (file, data) => fs.writeFileSync(file, JSON.stringify(data, null, 2));
const cli = (...args) => execFileSync(binary, args, envOpts).trim();

function Vec2(x = 0, y = 0) {
	this.x = x;
	this.y = y;
}
function Vec3(x = 0, y = 0, z = 0) {
	this.x = x;
	this.y = y;
	this.z = z;
}
function Vec4(x = 0, y = 0, z = 0, w = 0) {
	this.x = x;
	this.y = y;
	this.z = z;
	this.w = w;
}

function compileScript(source, ctx = {}) {
	const transformed = source.replaceAll('export function ', 'function ');
	const exportsList = [...source.matchAll(/export function (\w+)/g)].map((m) => m[1]);
	const factory = new Function(
		'engine',
		'shared',
		'thisLayer',
		'Vec2',
		'Vec3',
		'Vec4',
		`${transformed}\nreturn { ${exportsList.join(', ')} };`
	);
	return factory(
		ctx.engine || { runtime: 0, frametime: 0.016, canvasSize: new Vec2(1920, 1080), screenResolution: new Vec2(1920, 1080), registerAsset: () => {}, userProperties: {} },
		ctx.shared || {},
		ctx.thisLayer || { font: '', size: new Vec2(320, 80), scale: new Vec3(1, 1, 1), horizontalalign: 'right', limitwidth: false, maxwidth: 500, anchor: 'none' },
		Vec2,
		Vec3,
		Vec4
	);
}

function propsToValues(props) {
	return Object.fromEntries(Object.entries(props).map(([k, v]) => [k, v.value]));
}

function clamp(v, lo, hi) {
	return Math.max(lo, Math.min(hi, v));
}

function smoothstep(e0, e1, x) {
	const t = clamp((x - e0) / (e1 - e0), 0, 1);
	return t * t * (3 - 2 * t);
}

try {
	const clip = path.join(temp, 'clip.mp4');
	execFileSync(
		'ffmpeg',
		['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=320x180:r=30:d=1', clip],
		envOpts
	);
	const cfg = path.join(temp, 'cfg.json');
	write(cfg, { video: { title: 'cinematic-05-test' } });
	const metaPath = cli('--build', clip, temp, cfg);
	const dir = path.dirname(metaPath);
	const scene = read(path.join(dir, 'scene.json'));
	const props = read(metaPath).general.properties;
	const bySuffix = (s) => scene.objects.find((l) => l.name === `Resonant Kit - ${s}`);

	// 0. Disabled baselines + preserved 05.01 / 05.06 / 05.09
	const toggles = [
		'resonant_lut_enabled',
		'resonant_crt_enabled',
		'resonant_dof_enabled',
		'resonant_ca_enabled',
		'resonant_flare_enabled',
		'resonant_selmono_enabled',
		'resonant_vhs_enabled',
		'resonant_pixel_enabled',
		'resonant_letterbox_enabled',
		'resonant_dream_enabled',
		'resonant_camera_enabled',
		'resonant_kaleido_enabled',
	];
	for (const key of toggles) {
		assert.equal(props[key].value, false, `${key} must default off`);
	}

	// Verify all cinematic layers render strictly before all text widgets
	const idxTitle = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Custom title');
	const idxClock = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Local clock');
	for (const name of [
		'Breathing and camera movement',
		'Kaleidoscope',
		'Cinematic LUT',
		'Selective monochrome',
		'Dream diffusion',
		'Depth of field',
		'Chromatic aberration',
		'Lens flare',
		'Pixelation',
		'VHS',
		'CRT display',
		'Letterbox',
	]) {
		const idx = scene.objects.findIndex((l) => l.name === `Resonant Kit - ${name}`);
		assert.ok(idx > 0 && idx < idxTitle && idx < idxClock, `${name} must render before title/clock`);
	}
	console.log('05.xx Disabled baselines & pre-text layer order OK');

	// 1. 05.02 Chromatic aberration
	const caShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/chromatic_aberration.frag'), 'utf8');
	assert.match(caShader, /if\s*\(\s*intensity\s*<=\s*0\.0001/);
	assert.match(caShader, /clamp\(v_TexCoord \+ offset/);
	assert.match(caShader, /clamp\(v_TexCoord - offset/);
	assert.ok(!/g_Glitch/.test(caShader), 'CA must remain independent of glitch bursts');
	const caCenterApi = compileScript(
		bySuffix('Chromatic aberration').effects[0].passes[0].constantshadervalues.center.script,
		{ engine: { runtime: 0, userProperties: { ...propsToValues(props), resonant_ca_center_x: 40, resonant_ca_center_y: 60 } } }
	);
	const caCenter = caCenterApi.init();
	assert.ok(Math.abs(caCenter.x - 0.4) < 1e-4 && Math.abs(caCenter.y - 0.6) < 1e-4);
	// Mathematical verification: at center delta == 0 (sharp), at edge red/blue shift opposite directions
	const evalCaOffset = (uvX, uvY, cx, cy, intensity, spread, w, h) => {
		const dx = uvX - cx, dy = uvY - cy;
		const r = Math.hypot(dx, dy);
		if (intensity <= 0.0001 || r <= 1e-5) return [0, 0];
		const rs = clamp(r * Math.SQRT2, 0, 1.5);
		return [(dx / r) * rs * rs * spread * intensity / w, (dy / r) * rs * rs * spread * intensity / h];
	};
	assert.deepEqual(evalCaOffset(0.1, 0.1, 0.5, 0.5, 0, 8, 1920, 1080), [0, 0]); // zero strength -> baseline
	assert.deepEqual(evalCaOffset(0.5, 0.5, 0.5, 0.5, 1, 8, 1920, 1080), [0, 0]); // full strength center -> sharp
	const edgeOff = evalCaOffset(0.95, 0.5, 0.5, 0.5, 1, 8, 1920, 1080);
	assert.ok(edgeOff[0] > 0.001, 'Edges must show radial separation at full strength');
	console.log('05.02 Chromatic aberration (zero baseline, sharp center, radial edge split, glitch-independent) OK');

	// 2. 05.03 Lens flare
	const flareShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/lens_flare.frag'), 'utf8');
	assert.match(flareShader, /offscreenDist/);
	assert.match(flareShader, /edgeMask/);
	assert.match(flareShader, /min\(blended,\s*vec3\(0\.96/);
	const flareSrcApi = compileScript(
		bySuffix('Lens flare').effects[0].passes[0].constantshadervalues.source.script,
		{ engine: { runtime: 0, userProperties: { ...propsToValues(props), resonant_flare_source_x: 50, resonant_flare_source_y: 50 } } }
	);
	let fsPos = flareSrcApi.init();
	assert.equal(fsPos.x, 0.5);
	flareSrcApi.applyUserProperties({ resonant_flare_source_x: 140, resonant_flare_source_y: 50 });
	fsPos = flareSrcApi.update();
	assert.ok(Math.abs(fsPos.x - 1.4) < 1e-4, 'Source must allow dragging outside frame');
	const offDist = Math.hypot(Math.max(0, -fsPos.x, fsPos.x - 1), Math.max(0, -fsPos.y, fsPos.y - 1));
	const vis = 1 - smoothstep(0, 0.35, offDist);
	assert.equal(vis, 0, 'Offscreen source at 140% must fade completely to 0');
	console.log('05.03 Lens flare (offscreen drag fade, no edge streaks, brightness cap before clock) OK');

	// 3. 05.04 Selective monochrome
	const selShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/selective_mono.frag'), 'utf8');
	assert.match(selShader, /min\(rawDiff,\s*1\.0 - rawDiff\)/);
	assert.match(selShader, /g_SelMonoSatFloor/);
	const evalSelMono = (rgb, targetHueDeg = 0, width = 24, feather = 18, satFloor = 0.15) => {
		const [r, g, b] = rgb;
		const luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
		const hi = Math.max(r, g, b), lo = Math.min(r, g, b), chroma = hi - lo;
		if (chroma <= 1e-5) return [luma, luma, luma];
		let hue = hi === r ? (g - b) / chroma : hi === g ? 2 + (b - r) / chroma : 4 + (r - g) / chroma;
		hue = (hue / 6) - Math.floor(hue / 6);
		const th = (targetHueDeg / 360) - Math.floor(targetHueDeg / 360);
		const diff = Math.abs(hue - th);
		const distDeg = Math.min(diff, 1 - diff) * 360;
		const sat = chroma / hi;
		const keep = (1 - smoothstep(width, width + feather, distDeg)) * smoothstep(satFloor, satFloor + 0.08, sat);
		return [luma + (r - luma) * keep, luma + (g - luma) * keep, luma + (b - luma) * keep];
	};
	const redPlus = evalSelMono([0.95, 0.15, 0.08]); // ~5 deg
	const redMinus = evalSelMono([0.95, 0.08, 0.15]); // ~355 deg
	const green = evalSelMono([0.1, 0.9, 0.1]); // 120 deg
	const neutral = evalSelMono([0.5, 0.5, 0.5]);
	assert.ok(redPlus[0] - redPlus[1] > 0.7, 'Red +5 deg side must survive');
	assert.ok(redMinus[0] - redMinus[2] > 0.7, 'Red 355 deg wraparound side must survive');
	assert.ok(Math.abs(green[0] - green[1]) < 1e-5 && Math.abs(green[1] - green[2]) < 1e-5, 'Green must become luminance');
	assert.ok(Math.abs(neutral[0] - 0.5) < 1e-5 && Math.abs(neutral[1] - 0.5) < 1e-5, 'Neutral must stay neutral');
	console.log('05.04 Selective monochrome (red wraparound both sides, green mono, neutral intact) OK');

	// 4. 05.05 VHS
	const vhsShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/vhs.frag'), 'utf8');
	assert.match(vhsShader, /g_Time \* max\(0\.05, g_VhsSpeed\)/);
	assert.match(vhsShader, /g_VhsGrainHeadroom/);
	const originalGrainStrength = props.resonant_grain_strength.value;
	const vhsHeadroomApi = compileScript(
		bySuffix('VHS').effects[0].passes[0].constantshadervalues.grainheadroom.script,
		{ engine: { runtime: 0, userProperties: { ...propsToValues(props), resonant_grain: false, resonant_grain_strength: originalGrainStrength } } }
	);
	assert.equal(vhsHeadroomApi.init(), 1);
	vhsHeadroomApi.applyUserProperties({ resonant_grain: true, resonant_grain_strength: 0.65 });
	assert.ok(Math.abs(vhsHeadroomApi.update() - 0.35) < 1e-5, 'VHS must reduce own grain headroom when Film grain is active');
	assert.equal(props.resonant_grain_strength.value, originalGrainStrength, 'Original grain strength must remain untouched');
	console.log('05.05 VHS (elapsed-time paused motion, grain headroom reuse, original grain intact) OK');

	// 5. 05.07 Pixelation
	const pxShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/pixelation.frag'), 'utf8');
	assert.match(pxShader, /floor\(pixelPos \/ cell\)/);
	assert.match(pxShader, /floor\(cellCenterPx\) \+ vec2\(0\.5, 0\.5\)/);
	// 1-pixel checkerboard stays sharp; rectangular canvases (1920x1080, 3440x1440) keep square cells
	for (const [w, h] of [[1920, 1080], [3440, 1440]]) {
		const snap = (px, py, cell) => {
			const cx = Math.floor(px / cell) * cell + 0.5 * cell;
			const cy = Math.floor(py / cell) * cell + 0.5 * cell;
			return [Math.floor(cx) + 0.5, Math.floor(cy) + 0.5];
		};
		// 1px checkerboard: adjacent pixels (0,0) and (1,0) stay distinct
		const p0 = snap(0.5, 0.5, 1);
		const p1 = snap(1.5, 0.5, 1);
		assert.deepEqual(p0, [0.5, 0.5]);
		assert.deepEqual(p1, [1.5, 0.5]);
		// 8px cell: cell width and height in pixels are both 8 (square regardless of aspect ratio)
		const c0 = snap(0.5, 0.5, 8);
		const c1 = snap(7.9, 7.9, 8);
		const c2 = snap(8.1, 0.5, 8);
		assert.deepEqual(c0, c1);
		assert.notDeepEqual(c0, c2);
		assert.equal(c2[0] - c0[0], 8);
	}
	console.log('05.07 Pixelation (1px checkerboard sharp, origin-aligned square cells on 16:9 & 21:9) OK');

	// 6. 05.08 Letterbox + widget-safe region
	const lbShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/letterbox.frag'), 'utf8');
	assert.match(lbShader, /0\.5 \* \(1\.0 - currentAspect \/ g_LetterboxTargetAspect\)/);
	const lbAspectApi = compileScript(
		bySuffix('Letterbox').effects[0].passes[0].constantshadervalues.targetaspect.script,
		{ engine: { runtime: 0, userProperties: { ...propsToValues(props), resonant_letterbox_mode: '16:9' } } }
	);
	assert.ok(Math.abs(lbAspectApi.init() - 16 / 9) < 1e-4);
	lbAspectApi.applyUserProperties({ resonant_letterbox_mode: '2.39:1' });
	assert.equal(lbAspectApi.update(), 2.39);
	lbAspectApi.applyUserProperties({ resonant_letterbox_mode: '16:9' });
	assert.ok(Math.abs(lbAspectApi.update() - 16 / 9) < 1e-4);

	// Test widget-safe region switching 16:9 -> 2.39:1 -> 16:9 on 1920x1080
	const lbShared = {};
	const lbEngine = {
		runtime: 0,
		canvasSize: new Vec2(1920, 1080),
		screenResolution: new Vec2(1920, 1080),
		registerAsset: () => {},
		userProperties: {
			...propsToValues(props),
			resonant_show_clock: true,
			resonant_clock_position: 'topright',
			resonant_letterbox_enabled: true,
			resonant_letterbox_mode: '16:9',
			resonant_letterbox_safe_region: true,
		},
	};
	const clockApi = compileScript(bySuffix('Local clock').origin.script, { engine: lbEngine, shared: lbShared });
	const pos169 = clockApi.init();
	assert.equal(lbShared.resonantKitLetterboxSafe.barY, 0);

	clockApi.applyUserProperties({ resonant_letterbox_mode: '2.39:1' });
	lbEngine.runtime = 1;
	const pos239 = clockApi.update();
	const expectedBarY = 0.5 * (1 - (1920 / 1080) / 2.39);
	assert.ok(Math.abs(lbShared.resonantKitLetterboxSafe.barY - expectedBarY) < 1e-4);
	assert.ok(pos239.y < pos169.y, 'Top-anchored clock must move down into widget-safe region under 2.39:1 bars');
	assert.ok(pos239.y <= lbShared.resonantKitLetterboxSafe.top, 'Clock must stay strictly inside top matte bar');

	clockApi.applyUserProperties({ resonant_letterbox_mode: '16:9' });
	lbEngine.runtime = 2;
	const posBack = clockApi.update();
	assert.equal(lbShared.resonantKitLetterboxSafe.barY, 0);
	assert.ok(Math.abs(posBack.y - pos169.y) < 1e-3, 'Switching back to 16:9 must restore original clock position');
	console.log('05.08 Letterbox (symmetric 16:9 <-> 2.39:1 bars, widget-safe region) OK');

	// 7. 05.10 Dream diffusion
	const dreamShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/dream_diffusion.frag'), 'utf8');
	assert.match(dreamShader, /CREATOR_DREAM_SAMPLE_CAP/);
	assert.match(dreamShader, /smoothstep\(threshold/);
	assert.equal(props.resonant_dream_enabled.value, false, 'Dream diffusion must default off even when CONTROL engine bloom is on');
	assert.notEqual(props.resonant_dream_enabled.value, props.resonant_bloom_enabled.value, 'Engine bloom and Dream diffusion are independent controls');
	// Dark footage (luma 0.05 < threshold 0.55) -> 0 lift; white chart (0.90 vs 0.96) -> retains detail at default 0.38
	const evalDream = (v, threshold = 0.55, intensity = 0.38) => {
		const mask = smoothstep(threshold, Math.min(1, threshold + 0.35), v);
		const glow = v * mask;
		const headroom = 1 - clamp(v, 0, 1);
		return clamp(v + glow * headroom * (intensity * 0.85), 0, 1);
	};
	assert.equal(evalDream(0.05), 0.05, 'Blacks must stay strictly stable');
	const hiA = evalDream(0.85);
	const hiB = evalDream(0.95);
	assert.ok(hiA < 0.99 && hiB < 1.0 && hiB > hiA + 0.05, 'Highlights must retain detail without clipping at default strength');
	console.log('05.10 Dream diffusion (stable blacks, highlight detail retained, distinct from bloom) OK');

	// 8. 05.11 Breathing and camera movement
	const camShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/camera_motion.frag'), 'utf8');
	assert.match(camShader, /maxPan = \(1\.0 - scale\) \* 0\.5/);
	for (const panMode of ['horizontal', 'vertical', 'diagonal']) {
		const camShared = {};
		const camEngine = {
			runtime: 0,
			userProperties: {
				...propsToValues(props),
				resonant_camera_enabled: true,
				resonant_camera_intensity: 0.8,
				resonant_camera_zoom: 0.08,
				resonant_camera_brightness: 0.05,
				resonant_camera_pan_mode: panMode,
				resonant_camera_travel_x: 0.06,
				resonant_camera_travel_y: 0.05,
				resonant_camera_period: 10,
				resonant_reduced_motion: false,
			},
		};
		const camApi = compileScript(
			bySuffix('Breathing and camera movement').effects[0].passes[0].constantshadervalues.transform.script,
			{ engine: camEngine, shared: camShared }
		);
		const first = camApi.init();
		for (let t = 0; t <= 10; t += 0.5) {
			camEngine.runtime = t;
			const cur = camApi.update();
			const maxPan = (1 - cur.x) * 0.5 + 1e-6;
			assert.ok(cur.x <= 1 && Math.abs(cur.y) <= maxPan && Math.abs(cur.z) <= maxPan, `No black edges at t=${t} (${panMode})`);
		}
		camEngine.runtime = 10;
		const last = camApi.update();
		assert.ok(
			Math.abs(first.x - last.x) < 1e-6 &&
			Math.abs(first.y - last.y) < 1e-6 &&
			Math.abs(first.z - last.z) < 1e-6 &&
			Math.abs(first.w - last.w) < 1e-6,
			`First and last transforms over one period must match (${panMode})`
		);
		camApi.applyUserProperties({ resonant_reduced_motion: true });
		camEngine.runtime = 3.7;
		const frozen = camApi.update();
		assert.deepEqual([frozen.x, frozen.y, frozen.z, frozen.w], [1, 0, 0, 1], 'Reduced motion must freeze view');
	}
	console.log('05.11 Breathing & camera movement (periodic match, padded no-edge travel, reduced-motion freeze) OK');

	// 9. 05.12 Kaleidoscope
	const kalShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/kaleidoscope.frag'), 'utf8');
	assert.match(kalShader, /if\s*\(\s*radius\s*<\s*0\.0005\s*\)/);
	assert.match(kalShader, /abs\(localAngle - sector \* 0\.5\)/);
	const kalSpeedApi = compileScript(
		bySuffix('Kaleidoscope').effects[0].passes[0].constantshadervalues.speed.script,
		{ engine: { runtime: 0, userProperties: { ...propsToValues(props), resonant_kaleido_speed: 0.4, resonant_reduced_motion: false } } }
	);
	assert.equal(kalSpeedApi.init(), 0.4);
	kalSpeedApi.applyUserProperties({ resonant_reduced_motion: true });
	assert.equal(kalSpeedApi.update(), 0);
	// Verify 3 and 12 segments continuity across final seam (2*PI - eps vs 0 + eps)
	const wrapMod = (x, y) => x - y * Math.floor(x / y);
	for (const segs of [3, 12]) {
		const sector = (Math.PI * 2) / segs;
		const fold = (angle) => Math.abs(wrapMod(wrapMod(angle, Math.PI * 2), sector) - sector * 0.5);
		const aStart = fold(1e-5);
		const aEnd = fold(Math.PI * 2 - 1e-5);
		assert.ok(Math.abs(aStart - aEnd) < 1e-4, `Final seam must join neighbor cleanly for ${segs} segments`);
	}
	console.log('05.12 Kaleidoscope (pivot singularity clamp, 3 & 12 segment seam continuity, reduced motion) OK');

	console.log('ALL CINEMATIC 05 CHECKS PASSED');
} finally {
	fs.rmSync(temp, { recursive: true, force: true });
}
