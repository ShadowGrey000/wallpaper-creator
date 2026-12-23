// From rust/: node tests/roadmap-high-batch1.cjs after cargo build --release
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');

const root = path.resolve(__dirname, '..');
const kit = path.resolve(root, '../presets/control-resonant-1');
const binary = path.join(root, 'target/release/wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(root, 'target', 'roadmap-batch1-'));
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

const IScene = { BEFORE: -1, AFTER: 1 };

function compileScript(source, ctx = {}) {
	const transformed = source.replaceAll('export function ', 'function ');
	const exportsList = [...source.matchAll(/export function (\w+)/g)].map((m) => m[1]);
	const factory = new Function(
		'engine',
		'shared',
		'thisLayer',
		'thisScene',
		'Vec2',
		'Vec3',
		'Vec4',
		'IScene',
		'Date',
		`${transformed}\nreturn { ${exportsList.join(', ')} };`
	);
	return factory(
		ctx.engine || { runtime: 0, frametime: 0.016, canvasSize: new Vec2(2560, 1440), screenResolution: new Vec2(2560, 1440), userProperties: {} },
		ctx.shared || {},
		ctx.thisLayer || { visible: true, origin: new Vec3(), scale: new Vec3(1, 1, 1), size: new Vec2(100, 100), font: '' },
		ctx.thisScene || { createLayer: () => null },
		Vec2,
		Vec3,
		Vec4,
		IScene,
		ctx.Date || global.Date
	);
}

function propsToValues(props) {
	return Object.fromEntries(Object.entries(props).map(([k, v]) => [k, v.value]));
}

function makeFakeDate(y, m, d, hh = 12, mm = 0, ss = 0, ms = 0) {
	const fixed = new Date(y, m - 1, d, hh, mm, ss, ms);
	const fixedMs = fixed.getTime();
	function FakeDate(...args) {
		if (args.length === 0) return new Date(fixedMs);
		return new Date(...args);
	}
	FakeDate.now = () => fixedMs;
	return FakeDate;
}

try {
	// 1. Build temp wallpapers (auto audio + mute silent)
	const clip = path.join(temp, 'clip.mp4');
	execFileSync(
		'ffmpeg',
		['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=320x180:r=30:d=1', '-f', 'lavfi', '-i', 'sine=frequency=440:duration=1', '-c:a', 'aac', clip],
		envOpts
	);

	const builds = {};
	for (const audio of ['auto', 'mute']) {
		const cfg = path.join(temp, `cfg-${audio}.json`);
		write(cfg, { video: { title: `batch1-${audio}`, audio } });
		const metaPath = cli('--build', clip, temp, cfg);
		builds[audio] = {
			metaPath,
			dir: path.dirname(metaPath),
			scenePath: path.join(path.dirname(metaPath), 'scene.json'),
		};
	}

	// 2. Disabled-state defaults & save/reopen round-trip
	for (const audio of ['auto', 'mute']) {
		const m = read(builds[audio].metaPath);
		const p = m.general.properties;
		assert.equal(p.resonant_visualizer_enabled.value, false);
		assert.equal(p.resonant_rain_glass_enabled.value, false);
		assert.equal(p.resonant_water_ripples_enabled.value, false);
		assert.equal(p.resonant_flip_clock_enabled.value, false);
		assert.equal(p.resonant_date_calendar_mode.value, 'gregorian');
		assert.equal(p.resonant_hijri_day_offset.value, 0);
		assert.ok(p.resonant_visualizer_bins, `visualizer bins must exist on ${audio}`);
		assert.equal(Object.keys(p).some((k) => k.startsWith('resonant_audio_')), audio === 'auto');
	}

	// Apply preset enabling all 5 features, preserve custom prop + workshopid, save preset, reopen
	const autoMeta = read(builds.auto.metaPath);
	autoMeta.workshopid = '987654';
	autoMeta.general.properties.my_custom_flag = { type: 'bool', value: true, text: 'Custom', order: 500, index: 400 };
	write(builds.auto.metaPath, autoMeta);

	const enabledPreset = path.join(temp, 'enabled-preset.json');
	write(enabledPreset, {
		name: 'All five on',
		settings: {
			resonant_visualizer_enabled: true,
			resonant_visualizer_mode: 'ring',
			resonant_visualizer_bins: 128,
			resonant_rain_glass_enabled: true,
			resonant_rain_glass_refraction: 0.42,
			resonant_water_ripples_enabled: true,
			resonant_water_trigger: 'combined',
			resonant_flip_clock_enabled: true,
			resonant_date_calendar_mode: 'dual',
			resonant_hijri_day_offset: -1,
		},
	});
	cli('--apply-preset', builds.auto.metaPath, enabledPreset);
	const savedDir = path.join(temp, 'saved-presets');
	const savedPresetPath = cli('--save-preset', builds.auto.metaPath, savedDir, 'RoundTrip');
	const reopenedMeta = read(builds.auto.metaPath);
	const reopenedProps = reopenedMeta.general.properties;
	assert.equal(reopenedMeta.workshopid, '987654');
	assert.equal(reopenedProps.my_custom_flag.value, true);
	assert.equal(reopenedProps.resonant_visualizer_enabled.value, true);
	assert.equal(reopenedProps.resonant_visualizer_mode.value, 'ring');
	assert.equal(reopenedProps.resonant_visualizer_bins.value, 128);
	assert.equal(reopenedProps.resonant_rain_glass_enabled.value, true);
	assert.equal(reopenedProps.resonant_rain_glass_refraction.value, 0.42);
	assert.equal(reopenedProps.resonant_water_ripples_enabled.value, true);
	assert.equal(reopenedProps.resonant_flip_clock_enabled.value, true);
	assert.equal(reopenedProps.resonant_date_calendar_mode.value, 'dual');
	assert.equal(reopenedProps.resonant_hijri_day_offset.value, -1);

	const savedPreset = read(savedPresetPath);
	assert.equal(savedPreset.settings.resonant_visualizer_mode, 'ring');
	assert.equal(savedPreset.settings.resonant_date_calendar_mode, 'dual');
	console.log('Disabled-state defaults, apply/save preset, reopen & metadata preservation OK');

	// Reload scene for script tests
	const scene = read(builds.auto.scenePath);
	const bySuffix = (suffix) => scene.objects.find((l) => l.name === `Resonant Kit - ${suffix}`);

	// 3. Task 01.06 — Audio spectrum visualizer
	const visModeOptions = reopenedProps.resonant_visualizer_mode.options;
	assert.equal(visModeOptions.length, 3);
	for (const opt of visModeOptions) {
		assert.match(opt.label, /Spectrum/, `Option ${opt.value} must be labeled Spectrum`);
		assert.doesNotMatch(opt.label, /Waveform/i, `Option ${opt.value} must not claim time-domain Waveform`);
	}

	const visLayer = bySuffix('Audio spectrum');
	assert.ok(visLayer, 'Audio spectrum layer missing');
	const createdSegments = [];
	const audioBuf = { left: new Array(64).fill(0.5), right: new Array(64).fill(0.5) };
	const visEngine = {
		runtime: 0,
		frametime: 0.016,
		canvasSize: new Vec2(2560, 1440),
		screenResolution: new Vec2(2560, 1440),
		AUDIO_RESOLUTION_64: 64,
		registerAsset: (p) => p,
		registerAudioBuffers: () => audioBuf,
		userProperties: {
			...propsToValues(reopenedProps),
			resonant_audio_mute: true, // Visualizer must remain independent of FLAC mute!
			resonant_visualizer_enabled: true,
			resonant_visualizer_mode: 'bars',
			resonant_visualizer_bins: 16,
		},
	};
	const visShared = {};
	const visApi = compileScript(visLayer.alpha.script, {
		engine: visEngine,
		shared: visShared,
		thisScene: {
			createLayer: () => {
				const seg = { visible: false, origin: new Vec3(), angles: new Vec3(), scale: new Vec3(1, 1, 1), alpha: 0, color: null };
				createdSegments.push(seg);
				return seg;
			},
		},
	});
	visApi.init();
	visApi.update();
	assert.equal(createdSegments.filter((s) => s.visible).length, 16);
	assert.equal(visShared.resonantKitVisualizerInfo.label, 'Spectrum bars');
	assert.equal(visShared.resonantKitVisualizerInfo.waveformAvailable, false);
	// Check non-zero height even with resonant_audio_mute: true
	const barHeight = createdSegments[0].scale.y * 64;
	assert.ok(barHeight > 10, `Visualizer should react while muted, got bar height ${barHeight}`);

	// Ring closure at 16 and 128 bins
	for (const count of [16, 128]) {
		visApi.applyUserProperties({ resonant_visualizer_mode: 'ring', resonant_visualizer_bins: count });
		visApi.update();
		const active = createdSegments.filter((s) => s.visible);
		assert.equal(active.length, count);
		assert.equal(visShared.resonantKitVisualizerInfo.label, 'Spectrum ring');
		const expectedStep = (2 * Math.PI) / count;
		const angles = active.map((s) => (s.angles.z * Math.PI) / 180);
		for (let i = 0; i < count; i++) {
			let diff = angles[(i + 1) % count] - angles[i];
			if (diff < 0) diff += 2 * Math.PI;
			assert.ok(
				Math.abs(diff - expectedStep) < 1e-5,
				`Ring gap mismatch at i=${i}, count=${count}: ${diff} vs ${expectedStep}`
			);
		}
	}

	// Thin line mode at 16 and 128 bins
	for (const count of [16, 128]) {
		visApi.applyUserProperties({ resonant_visualizer_mode: 'line', resonant_visualizer_bins: count });
		visApi.update();
		assert.equal(createdSegments.filter((s) => s.visible).length, count - 1);
		assert.equal(visShared.resonantKitVisualizerInfo.label, 'Spectrum thin line');
	}

	// Silence decays to 0
	audioBuf.left.fill(0);
	audioBuf.right.fill(0);
	visApi.applyUserProperties({ resonant_visualizer_mode: 'bars', resonant_visualizer_bins: 16, resonant_visualizer_smoothing: 0 });
	visApi.update();
	assert.ok(Math.abs(createdSegments[0].scale.y * 64 - 4) < 1e-3, 'Silence should return bars to baseline');
	console.log('01.06 Audio spectrum (16/128 bins, bars/ring/line closure, mute-independence, silence decay) OK');

	// 4. Task 02.03 — Rain on glass
	const idxRain = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Rain on glass');
	const idxTitle = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Custom title');
	const idxClock = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Local clock');
	const idxDate = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Weekday and date');
	const idxCalCard = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Calendar card');
	assert.ok(idxRain >= 0 && idxRain < idxTitle && idxRain < idxClock && idxRain < idxDate && idxRain < idxCalCard);

	const rainShader = fs.readFileSync(path.join(builds.auto.dir, 'shaders/resonant_kit/effects/rain_glass.frag'), 'utf8');
	assert.match(rainShader, /if\s*\(\s*g_RainGlassRefraction\s*<=\s*0\.0001\s*\)/);
	assert.match(rainShader, /g_Time/);
	assert.match(rainShader, /clamp\(.*halfPixel/);
	console.log('02.03 Rain on glass (layer order, zero-refraction bypass, g_Time animation, UV clamp) OK');

	// 5. Task 02.10 — Water ripples
	const idxWater = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Water ripples');
	const idxWaterIn = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Water ripple input');
	assert.ok(idxWater >= 0 && idxWater < idxTitle);
	assert.ok(idxWaterIn >= 0 && idxWaterIn < idxTitle);

	const waterShader = fs.readFileSync(path.join(builds.auto.dir, 'shaders/resonant_kit/effects/water_ripples.frag'), 'utf8');
	assert.match(waterShader, /if\s*\(\s*mask\s*<=\s*0\.0001\s*\)/);
	assert.match(waterShader, /clamp\(.*halfPixel/);

	const waterShared = {};
	const waterEngine = {
		runtime: 10,
		frametime: 0.016,
		canvasSize: new Vec2(2560, 1440),
		screenResolution: new Vec2(2560, 1440),
		userProperties: {
			...propsToValues(reopenedProps),
			resonant_water_ripples_enabled: true,
			resonant_water_trigger: 'combined',
			resonant_water_mask_left: 0,
			resonant_water_mask_right: 100,
			resonant_water_mask_top: 55,
			resonant_water_mask_bottom: 100,
			resonant_water_interval: 2.2,
		},
	};
	const waterInputLayer = bySuffix('Water ripple input');
	const waterLayer = bySuffix('Water ripples');
	const waterPassVals = waterLayer.effects[0].passes[0].constantshadervalues;
	const waterInputApi = compileScript(waterInputLayer.visible.script, {
		engine: waterEngine,
		shared: waterShared,
		thisLayer: { visible: true },
	});
	const wave0Api = compileScript(waterPassVals.wave0.script, { engine: waterEngine, shared: waterShared });
	const periodicApi = compileScript(waterPassVals.periodic.script, { engine: waterEngine, shared: waterShared });

	assert.equal(waterInputApi.init(), true);
	wave0Api.init();
	assert.equal(periodicApi.init(), 2.2);

	// Click outside mask (world y=1200 -> v = 1 - 1200/1440 = 0.167 < 0.55)
	waterInputApi.cursorDown({ worldPosition: new Vec2(1280, 1200) });
	assert.equal(wave0Api.update().w, 0, 'Click outside mask must not create wave');

	// Click inside mask (world y=200 -> v = 1 - 200/1440 = 0.861 >= 0.55)
	waterInputApi.cursorDown({ worldPosition: new Vec2(1280, 200) });
	const w0 = wave0Api.update();
	assert.equal(w0.w, 1, 'Click inside mask must create wave');
	assert.ok(Math.abs(w0.x - 0.5) < 1e-3);
	assert.ok(Math.abs(w0.y - (1 - 200 / 1440)) < 1e-3);

	// Trigger modes
	periodicApi.applyUserProperties({ resonant_water_trigger: 'click' });
	assert.equal(periodicApi.update(), 0);
	waterInputApi.applyUserProperties({ resonant_water_trigger: 'periodic' });
	assert.equal(waterInputApi.update(), false);
	wave0Api.applyUserProperties({ resonant_water_trigger: 'periodic' });
	assert.equal(wave0Api.update().w, 0);
	console.log('02.10 Water ripples (mask gating, click vs outside, trigger modes, UV clamp) OK');

	// 6. Task 04.01 — Flip clock
	const flipLayer = bySuffix('Flip clock');
	const flipShared = {};
	let currentMs = new Date(2026, 11, 19, 9, 59, 59, 990).getTime();
	function StepDate(...args) {
		if (args.length === 0) return new Date(currentMs);
		return new Date(...args);
	}
	StepDate.now = () => currentMs;
	const setTime = (y, m, d, hh, mm, ss, ms = 0) => {
		currentMs = new Date(y, m - 1, d, hh, mm, ss, ms).getTime();
	};
	const advanceMs = (ms) => {
		currentMs += ms;
	};
	const flipEngine = {
		runtime: 0,
		frametime: 0.016,
		canvasSize: new Vec2(2560, 1440),
		screenResolution: new Vec2(2560, 1440),
		userProperties: {
			...propsToValues(reopenedProps),
			resonant_flip_clock_enabled: true,
			resonant_clock_24h: true,
			resonant_clock_seconds: false,
			resonant_clock_digits: 'western',
			resonant_flip_clock_duration: 0.4,
		},
	};
	const flipApi = compileScript(flipLayer.visible.script, {
		engine: flipEngine,
		shared: flipShared,
		thisLayer: { visible: true, origin: new Vec3(), size: new Vec2() },
		Date: StepDate,
	});
	const slotApis = [];
	for (let i = 0; i < 4; i++) {
		const back = bySuffix(`Flip clock slot ${i} back`);
		const front = bySuffix(`Flip clock slot ${i} front`);
		slotApis.push({
			backVis: compileScript(back.visible.script, { engine: flipEngine, shared: flipShared, thisLayer: { origin: new Vec3(), scale: new Vec3(1, 1, 1) } }),
			backText: compileScript(back.text.script, { engine: flipEngine, shared: flipShared }),
			backState: compileScript(back.effects[0].passes[0].constantshadervalues.flipstate.script, { engine: flipEngine, shared: flipShared }),
			frontVis: compileScript(front.visible.script, { engine: flipEngine, shared: flipShared, thisLayer: { origin: new Vec3(), scale: new Vec3(1, 1, 1) } }),
			frontText: compileScript(front.text.script, { engine: flipEngine, shared: flipShared }),
			frontState: compileScript(front.effects[0].passes[0].constantshadervalues.flipstate.script, { engine: flipEngine, shared: flipShared }),
		});
	}

	flipApi.init();
	flipApi.update(); // initialize 09:59:59.990
	assert.deepEqual(slotApis.map((s) => s.frontText.update()), ['0', '9', '5', '9']);
	assert.equal(slotApis[0].backVis.update(), false);

	// Advance 16ms across 09:59 -> 10:00 (all 4 digits change)
	advanceMs(16);
	flipEngine.runtime += 0.016;
	flipEngine.frametime = 0.016;
	flipApi.update();
	// Advance to p = 0.25 (+100ms / 400ms)
	advanceMs(100);
	flipEngine.runtime += 0.1;
	flipEngine.frametime = 0.1;
	flipApi.update();
	assert.deepEqual(slotApis.map((s) => s.backVis.update()), [true, true, true, true]);
	assert.deepEqual(slotApis.map((s) => s.backText.update()), ['1', '0', '0', '0']);
	assert.deepEqual(slotApis.map((s) => s.frontText.update()), ['0', '9', '5', '9']);
	assert.equal(slotApis[0].backState.update().x, 1);
	assert.equal(slotApis[0].frontState.update().x, 2);

	// Advance past midpoint to p = 0.75 (+200ms / 400ms)
	advanceMs(200);
	flipEngine.runtime += 0.2;
	flipEngine.frametime = 0.2;
	flipApi.update();
	assert.deepEqual(slotApis.map((s) => s.backText.update()), ['0', '9', '5', '9']);
	assert.deepEqual(slotApis.map((s) => s.frontText.update()), ['1', '0', '0', '0']);
	assert.equal(slotApis[0].backState.update().x, 3);
	assert.equal(slotApis[0].frontState.update().x, 4);

	// Finish flip (+200ms -> p >= 1.0)
	advanceMs(200);
	flipEngine.runtime += 0.2;
	flipEngine.frametime = 0.2;
	flipApi.update();
	assert.deepEqual(slotApis.map((s) => s.backVis.update()), [false, false, false, false]);
	assert.deepEqual(slotApis.map((s) => s.frontText.update()), ['1', '0', '0', '0']);
	assert.equal(slotApis[0].frontState.update().x, 0);

	// Jump to 10:00:59.990 (snaps cleanly because >1.5s jump), then roll 16ms to 10:01:00.006 -> ONLY slot 3 flips
	setTime(2026, 12, 19, 10, 0, 59, 990);
	flipEngine.runtime += 0.016;
	flipEngine.frametime = 0.016;
	flipApi.update();
	advanceMs(16);
	flipEngine.runtime += 0.016;
	flipApi.update();
	assert.deepEqual(slotApis.map((s) => s.backVis.update()), [false, false, false, true]);

	// Finish 10:01
	advanceMs(450);
	flipEngine.runtime += 0.45;
	flipEngine.frametime = 0.45;
	flipApi.update();
	assert.deepEqual(slotApis.map((s) => s.frontText.update()), ['1', '0', '0', '1']);

	// Jump to 23:59:59.990 (snaps cleanly), then roll 16ms to 00:00:00.006 -> all 4 flip
	setTime(2026, 12, 19, 23, 59, 59, 990);
	flipEngine.runtime += 0.016;
	flipEngine.frametime = 0.016;
	flipApi.update();
	advanceMs(16);
	flipEngine.runtime += 0.016;
	flipApi.update();
	assert.deepEqual(slotApis.map((s) => s.backVis.update()), [true, true, true, true]);
	// Simulate long sleep mid-flip (dt=5.0s, +5000ms) -> snaps immediately to idle 00:00
	advanceMs(5000);
	flipEngine.runtime += 5.0;
	flipEngine.frametime = 5.0;
	flipApi.update();
	assert.deepEqual(slotApis.map((s) => s.backVis.update()), [false, false, false, false]);
	assert.deepEqual(slotApis.map((s) => s.frontText.update()), ['0', '0', '0', '0']);
	assert.equal(slotApis[0].frontState.update().x, 0);

	// Disabled state hides all
	flipApi.applyUserProperties({ resonant_flip_clock_enabled: false });
	flipApi.update();
	assert.deepEqual(slotApis.map((s) => s.frontVis.update()), [false, false, false, false]);
	console.log('04.01 Flip clock (09:59->10:00, single-digit 10:00->10:01, 23:59->00:00, sleep snap, disabled) OK');

	// 7. Task 04.10 — Hijri calendar (Tabular Civil, 1900–2199, offset, dual, fallback, Gregorian keys)
	const dateLayer = bySuffix('Weekday and date');
	const headingLayer = bySuffix('Calendar heading');
	const daysLayer = bySuffix('Calendar days');

	function runDateFixture(y, m, d, propsOverride = {}) {
		const sh = { resonantKitCalendarView: { year: y, month: m - 1 } };
		const eng = {
			runtime: 0,
			frametime: 0.016,
			registerAsset: () => {},
			userProperties: {
				...propsToValues(reopenedProps),
				resonant_show_date: true,
				resonant_date_language: 'english',
				resonant_date_format: 'long',
				resonant_date_calendar_mode: 'hijri',
				resonant_hijri_day_offset: 0,
				...propsOverride,
			},
		};
		const FakeD = makeFakeDate(y, m, d);
		const dApi = compileScript(dateLayer.text.script, { engine: eng, shared: sh, Date: FakeD });
		const hApi = compileScript(headingLayer.text.script, { engine: eng, shared: sh, thisLayer: { font: '' }, Date: FakeD });
		const gApi = compileScript(daysLayer.text.script, { engine: eng, shared: sh, Date: FakeD });
		dApi.init();
		hApi.init();
		gApi.init();
		return {
			text: dApi.update(),
			heading: hApi.update(),
			grid: gApi.update(),
			dateKey: sh.resonantKitDateKey,
			cells: sh.resonantKitCalendarCells,
		};
	}

	const fixtures = [
		[2024, 3, 10, "29 Sha'ban 1445 AH"],
		[2024, 3, 11, '1 Ramadan 1445 AH'],
		[2025, 2, 28, "29 Sha'ban 1446 AH"],
		[2025, 3, 1, '1 Ramadan 1446 AH'],
		[2026, 2, 17, "29 Sha'ban 1447 AH"],
		[2026, 2, 18, '1 Ramadan 1447 AH'],
	];
	for (const [y, m, d, expected] of fixtures) {
		const res = runDateFixture(y, m, d);
		assert.ok(res.text.includes(expected), `${y}-${m}-${d}: expected "${expected}", got "${res.text}"`);
		const expectedKey = `${y}-${String(m).padStart(2, '0')}-${String(d).padStart(2, '0')}`;
		assert.equal(res.dateKey, expectedKey, 'Event key must remain Gregorian');
	}

	// Day correction (-1 / +1)
	assert.ok(runDateFixture(2024, 3, 11, { resonant_hijri_day_offset: -1 }).text.includes("29 Sha'ban 1445 AH"));
	assert.ok(runDateFixture(2024, 3, 11, { resonant_hijri_day_offset: 1 }).text.includes('2 Ramadan 1445 AH'));

	// Dual mode (English & Arabic)
	const dualEn = runDateFixture(2024, 3, 11, { resonant_date_calendar_mode: 'dual' });
	assert.ok(dualEn.text.includes('11 March 2024') && dualEn.text.includes('1 Ramadan 1445 AH'));
	assert.ok(dualEn.heading.includes('March 2024') && dualEn.heading.includes('1445 AH'));
	assert.ok(dualEn.cells.some((c) => c.key === '2024-03-11' && c.hijriDay === 1));

	const dualAr = runDateFixture(2024, 3, 11, { resonant_date_calendar_mode: 'dual', resonant_date_language: 'arabic' });
	assert.ok(dualAr.text.includes('رمضان') && dualAr.text.includes('مارس'));
	assert.ok(dualAr.heading.includes('رمضان') && dualAr.heading.includes('مارس'));

	// Out-of-range fallback (1899-12-31, 2200-01-01)
	for (const [y, m, d] of [[1899, 12, 31], [2200, 1, 1]]) {
		const res = runDateFixture(y, m, d, { resonant_date_calendar_mode: 'hijri' });
		assert.doesNotMatch(res.text, /AH|null|NaN|undefined/);
		assert.doesNotMatch(res.heading, /AH|null|NaN|undefined/);
		assert.ok(res.text.includes(String(y)), `Fallback should show Gregorian year ${y}, got "${res.text}"`);
	}

	console.log('04.10 Hijri calendar (boundaries, day offset, dual EN/AR, out-of-range fallback, Gregorian keys) OK');
	console.log('ALL BATCH 1 CHECKS PASSED');
} finally {
	fs.rmSync(temp, { recursive: true, force: true });
}
