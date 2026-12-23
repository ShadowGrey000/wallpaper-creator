// From rust/: node tests/roadmap-high-batch2.cjs after cargo build --release
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');

const root = path.resolve(__dirname, '..');
const kit = path.resolve(root, '../presets/control-resonant-1');
const binary = path.join(root, 'target/release/wallpaper-creator.exe');
const temp = fs.mkdtempSync(path.join(root, 'target', 'roadmap-batch2-'));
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
		ctx.engine || { runtime: 0, frametime: 0.016, canvasSize: new Vec2(2560, 1440), screenResolution: new Vec2(2560, 1440), registerAsset: () => {}, userProperties: {} },
		ctx.shared || {},
		ctx.thisLayer || { font: '', size: new Vec2(600, 120), scale: new Vec3(1, 1, 1), horizontalalign: 'center', limitwidth: false, maxwidth: 500, anchor: 'none' },
		Vec2,
		Vec3,
		Vec4
	);
}

function propsToValues(props) {
	return Object.fromEntries(Object.entries(props).map(([k, v]) => [k, v.value]));
}

function pngDimensions(filePath) {
	const buf = fs.readFileSync(filePath);
	assert.deepEqual(buf.subarray(0, 8), Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]));
	return [buf.readUInt32BE(16), buf.readUInt32BE(20)];
}

try {
	const clip = path.join(temp, 'clip.mp4');
	execFileSync(
		'ffmpeg',
		['-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=320x180:r=30:d=1', clip],
		envOpts
	);
	const cfg = path.join(temp, 'cfg.json');
	write(cfg, { video: { title: 'batch2-test' } });
	const metaPath = cli('--build', clip, temp, cfg);
	const dir = path.dirname(metaPath);
	const scene = read(path.join(dir, 'scene.json'));
	const props = read(metaPath).general.properties;
	const bySuffix = (s) => scene.objects.find((l) => l.name === `Resonant Kit - ${s}`);

	// Verify disabled defaults
	assert.equal(props.resonant_lut_enabled.value, false);
	assert.equal(props.resonant_crt_enabled.value, false);
	assert.equal(props.resonant_crt_flicker_enabled.value, false);
	assert.equal(props.resonant_dof_enabled.value, false);
	assert.equal(props.resonant_widget_edit_mode.value, false);
	assert.equal(props.resonant_quote_autofit.value, false);
	assert.equal(props.resonant_reduced_motion.value, false);

	// 1. Task 05.01 — Cinematic LUTs
	const lutPng = path.join(dir, 'materials/resonant_kit/effects/lut_table.png');
	assert.deepEqual(pngDimensions(lutPng), [289, 17]);
	const identityBytes = fs.readFileSync(lutPng);

	const warmCube = path.join(temp, 'warm.cube');
	let cubeText = 'TITLE "Warm 2x2x2"\nLUT_3D_SIZE 2\n';
	for (let b = 0; b < 2; b++) {
		for (let g = 0; g < 2; g++) {
			for (let r = 0; r < 2; r++) {
				cubeText += `${Math.min(1, r * 1.1).toFixed(4)} ${g.toFixed(4)} ${(b * 0.85).toFixed(4)}\n`;
			}
		}
	}
	fs.writeFileSync(warmCube, cubeText);
	const imported = cli('--import-lut', dir, warmCube);
	assert.match(imported, /Warm 2x2x2 \(2x2x2\)/);
	assert.deepEqual(pngDimensions(lutPng), [4, 2]);
	const validCustomBytes = fs.readFileSync(lutPng);
	assert.notDeepEqual(validCustomBytes, identityBytes);

	// Malformed & PQ LUTs must fail WITHOUT losing previous valid LUT
	const badCube = path.join(temp, 'bad.cube');
	fs.writeFileSync(badCube, 'LUT_3D_SIZE 2\n0 0 0\n1 1 1\n');
	assert.throws(() => cli('--import-lut', dir, badCube));
	assert.deepEqual(fs.readFileSync(lutPng), validCustomBytes);

	const pqCube = path.join(temp, 'pq.cube');
	fs.writeFileSync(pqCube, '# COLOR_SPACE PQ\n' + cubeText);
	assert.throws(() => cli('--import-lut', dir, pqCube));
	assert.deepEqual(fs.readFileSync(lutPng), validCustomBytes);

	// Reset restores identity 289x17
	cli('--reset-lut', dir);
	assert.deepEqual(pngDimensions(lutPng), [289, 17]);
	console.log('05.01 Cinematic LUT (identity 289x17, import valid, reject malformed/PQ, reset) OK');

	// Verify layer ordering: LUT, DoF, CRT strictly before all widgets
	const idxTitle = scene.objects.findIndex((l) => l.name === 'Resonant Kit - Custom title');
	for (const name of ['Cinematic LUT', 'Depth of field', 'CRT display']) {
		const idx = scene.objects.findIndex((l) => l.name === `Resonant Kit - ${name}`);
		assert.ok(idx > 0 && idx < idxTitle, `${name} must render before Custom title`);
	}

	// 2. Task 05.06 — CRT display
	const crtShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/crt.frag'), 'utf8');
	assert.match(crtShader, /g_CrtBorderColor/);
	assert.match(crtShader, /warped\.x < 0\.0 \|\| warped\.x > 1\.0/);
	assert.match(crtShader, /1080\.0/); // resolution-normalized scanlines
	const crtFlickerApi = compileScript(
		bySuffix('CRT display').effects[0].passes[0].constantshadervalues.flicker.script,
		{
			engine: {
				runtime: 0,
				userProperties: {
					...propsToValues(props),
					resonant_crt_flicker_enabled: false,
					resonant_crt_flicker_strength: 0.05,
					resonant_reduced_motion: false,
				},
			},
		}
	);
	assert.equal(crtFlickerApi.init(), 0);
	crtFlickerApi.applyUserProperties({ resonant_crt_flicker_enabled: true });
	assert.equal(crtFlickerApi.update(), 0.05);
	crtFlickerApi.applyUserProperties({ resonant_reduced_motion: true });
	assert.equal(crtFlickerApi.update(), 0);
	console.log('05.06 CRT display (border fill, normalized scanlines, flicker & reduced-motion suppression) OK');

	// 3. Task 05.09 — Depth of field / tilt-shift
	const dofShader = fs.readFileSync(path.join(dir, 'shaders/resonant_kit/effects/depth_focus.frag'), 'utf8');
	assert.match(dofShader, /if\s*\(\s*blurFactor\s*<=\s*0\.001\s*\)/);
	assert.match(dofShader, /clamp\(uv,\s*halfPixel/);
	const dofVals = bySuffix('Depth of field').effects[0].passes[0].constantshadervalues;
	const dofEngine = {
		runtime: 0,
		userProperties: {
			...propsToValues(props),
			resonant_dof_mode: 'spot',
			resonant_dof_center_x: 35,
			resonant_dof_center_y: 40,
			resonant_dof_angle: 45,
			resonant_dof_band_width: 0.2,
			resonant_dof_falloff: 0.15,
			resonant_dof_radius: 12,
		},
	};
	const modeApi = compileScript(dofVals.mode.script, { engine: dofEngine });
	const centerApi = compileScript(dofVals.center.script, { engine: dofEngine });
	const paramsApi = compileScript(dofVals.params.script, { engine: dofEngine });
	assert.equal(modeApi.init(), 0);
	const c = centerApi.init();
	assert.ok(Math.abs(c.x - 0.35) < 1e-4 && Math.abs(c.y - 0.4) < 1e-4);
	modeApi.applyUserProperties({ resonant_dof_mode: 'band' });
	assert.equal(modeApi.update(), 1);
	const p = paramsApi.init();
	assert.ok(Math.abs(p.z - Math.PI / 4) < 1e-4);
	assert.equal(p.w, 12);
	console.log('05.09 Depth of field / tilt-shift (spot & diagonal band, sharp bypass, UV clamp) OK');

	// 4. Task 06.07 — Draggable widgets
	const dragShared = {};
	const dragEngine = {
		runtime: 0,
		canvasSize: new Vec2(2560, 1440),
		screenResolution: new Vec2(2560, 1440),
		registerAsset: () => {},
		userProperties: {
			...propsToValues(props),
			resonant_show_clock: true,
			resonant_show_date: true,
			resonant_clock_offset_x: 0,
			resonant_clock_offset_y: 0,
			resonant_date_offset_x: 0,
			resonant_date_offset_y: 0,
			resonant_widget_edit_mode: false,
			resonant_widget_drag_snap: 10,
		},
	};
	const clockOrig = compileScript(bySuffix('Local clock').origin.script, {
		engine: dragEngine,
		shared: dragShared,
		thisLayer: { font: '', size: new Vec2(300, 80), scale: new Vec3(1, 1, 1), horizontalalign: 'right', limitwidth: false, maxwidth: 500, anchor: 'none' },
	});
	const dateOrig = compileScript(bySuffix('Weekday and date').origin.script, {
		engine: dragEngine,
		shared: dragShared,
		thisLayer: { font: '', size: new Vec2(300, 50), scale: new Vec3(1, 1, 1), horizontalalign: 'right', limitwidth: true, maxwidth: 500, anchor: 'none' },
	});
	clockOrig.init();
	dateOrig.init();
	const dateBefore = { ...dragShared.resonantKitWidgetOffsets.date };

	// Edit mode OFF: drag must NOT move clock
	clockOrig.cursorDown({ worldPosition: new Vec2(2000, 200) });
	clockOrig.cursorMove({ worldPosition: new Vec2(1800, 300) });
	clockOrig.cursorUp();
	assert.equal(dragShared.resonantKitWidgetOffsets.clock.x, 0);

	// Edit mode ON: drag clock across date -> ONLY clock moves
	clockOrig.applyUserProperties({ resonant_widget_edit_mode: true });
	dateOrig.applyUserProperties({ resonant_widget_edit_mode: true });
	clockOrig.cursorDown({ worldPosition: new Vec2(2000, 200) });
	clockOrig.cursorMove({ worldPosition: new Vec2(1893, 253) }); // dx=-107 -> snap -110, dy=-53 -> snap -50
	dateOrig.cursorMove({ worldPosition: new Vec2(1893, 253) }); // must ignore since clock captured drag
	clockOrig.cursorUp();
	assert.equal(dragShared.resonantKitWidgetOffsets.clock.x, -110);
	assert.equal(dragShared.resonantKitWidgetOffsets.clock.y, -50);
	assert.equal(dragShared.resonantKitWidgetOffsets.date.x, dateBefore.x);
	assert.equal(dragShared.resonantKitWidgetOffsets.date.y, dateBefore.y);

	// Cancel restores original anchor
	dragShared.resonantKitWidgetDragCancel = true;
	dragEngine.runtime = 1;
	clockOrig.update();
	assert.equal(dragShared.resonantKitWidgetOffsets.clock.x, 0);
	assert.equal(dragShared.resonantKitWidgetOffsets.clock.y, 0);
	console.log('06.07 Draggable widgets (edit-mode gate, single capture, snap, cancel restore) OK');

	// 5. Task 07.03 — Automatic quote fitting (portrait + ultrawide, ellipsis & split)
	const longEn =
		'In the quiet architecture of memory, every carefully shaped question opens another corridor of understanding across languages, borders, and time; patience turns long journeys into steady light and teaches the observant mind to weigh every syllable before speaking.';
	const longAr =
		'في هدوء الذاكرة تتسع الأسئلة الصادقة لمسارات جديدة من الفهم عبر اللغات والأزمنة، ويمنح الصبر العقل المتأمل قدرة على وزن المعنى قبل النطق به.';
	const packed = `${longEn}\t${longAr}\tExample Author\tphilosophy\timported`;
	const kitTitleLayer = read(path.join(kit, 'settings.json')).layers.find((l) => l.name === 'Custom title');
	const patchedScript = kitTitleLayer.text.script.replace("const packed = /*CREATOR_QUOTES*/'';", `const packed = ${JSON.stringify(packed)};`);

	for (const [label, screenW, screenH] of [['portrait', 1080, 1920], ['ultrawide', 3440, 1440]]) {
		for (const overflow of ['ellipsis', 'split']) {
			const fitShared = {};
			const fitEngine = {
				runtime: 0,
				canvasSize: new Vec2(screenW, screenH),
				screenResolution: new Vec2(screenW, screenH),
				userProperties: {
					...propsToValues(props),
					resonant_show_title: true,
					resonant_quote_autofit: true,
					resonant_quote_min_scale: 0.45,
					resonant_quote_max_lines: 4,
					resonant_quote_overflow: overflow,
					resonant_quote_author: true,
					resonant_quote_language: 'english',
					resonant_quote_source: 'all',
					resonant_quote_category: 'all',
					resonant_quote_auto: true,
					resonant_title_size: 28,
					resonant_title_width: 75,
				},
			};
			const api = compileScript(patchedScript, { engine: fitEngine, shared: fitShared });
			const output = api.init();
			const fit = fitShared.resonantKitQuoteFit;
			assert.ok(fit, `Missing fit metadata for ${label}/${overflow}`);
			assert.equal(fit.clipped, false);
			assert.ok(fit.scale >= 0.45 && fit.scale <= 1.0);
			assert.ok(fit.authorReserved > 0, 'Must reserve explicit space for author');
			assert.ok(fit.totalHeight <= fit.rectH + 1, `Overflowed rectH on ${label}/${overflow}: ${fit.totalHeight} > ${fit.rectH}`);
			assert.ok(output.endsWith('\n— Example Author'), `Author must sit on its own reserved line on ${label}/${overflow}`);
		}
	}
	console.log('07.03 Automatic quote fitting (portrait & ultrawide, ellipsis & split, author reserve) OK');
	console.log('ALL BATCH 2 CHECKS PASSED');
} finally {
	fs.rmSync(temp, { recursive: true, force: true });
}
