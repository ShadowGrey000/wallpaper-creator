'use strict';

const rainMaterial = engine.registerAsset('materials/resonant_kit/weather_rain.json', true);
const snowMaterial = engine.registerAsset('materials/resonant_kit/weather_snow.json', true);
const prefix = 'Resonant Kit - ';
const budget = 480;
const referenceArea = 1920 * 1080;
const radians = Math.PI / 180;
const stride = 9; // position, UV, RGBA
const settings = {};
const rain = { material: rainMaterial, name: 'Rain streaks', particles: [] };
const snow = { material: snowMaterial, name: 'Snowflakes', particles: [] };
const farSnow = { material: snowMaterial, name: 'Far snowflakes', particles: [], near: false };
const nearSnow = { material: snowMaterial, name: 'Near snowflakes', particles: [], near: true };
const wind = { x: 0, y: 0 };
let fog;
let dust;
let previousSize = '';

function setting(key, fallback) {
    const value = settings['resonant_' + key];
    return value === undefined ? fallback : value;
}

function seasonalSetting(key, fallback) {
    const seasonal = shared.resonantDynamic && shared.resonantDynamic.seasonal;
    return setting(key, fallback) || Boolean(seasonal && seasonal[key]);
}

function layerWind(key) {
    const influence = setting(key + '_wind_influence', 1);
    return { x: wind.x * influence, y: wind.y * influence };
}

function setNativeWind(layer, key) {
    if (!layer) return;
    const flow = layerWind(key);
    const strength = Math.hypot(flow.x, flow.y);
    // Control point 7 is reserved for wind. Move it out of range at zero
    // influence so the original native operators run without a wind force.
    const distance = 9600 - 7200 * strength;
    layer.instance.controlpoint7 = strength === 0
        ? new Vec3(0, 0, 1000000)
        : new Vec3(flow.x / strength * distance, flow.y / strength * distance, 0);
}

function updateWind() {
    // 0 degrees = right, 90 = up in scene coordinates.
    const angle = setting('wind_direction', 0) * radians;
    const speed = setting('wind_speed', 0);
    wind.x = speed * Math.cos(angle);
    wind.y = speed * Math.sin(angle);
    shared.resonantWeatherWind = wind;
    setNativeWind(fog, 'fog');
    setNativeWind(dust, 'dust');
}

export function init() {
    fog = thisScene.getLayer(prefix + 'Fog (calm)');
    dust = thisScene.getLayer(prefix + 'Dust motes');
    thunderSound = thisScene.getLayer(prefix + 'Thunder');
    applyUserProperties(engine.userProperties);
    return false;
}

export function applyUserProperties(changed) {
    const seed = setting('ambient_seed', 271);
    const strikeInterval = setting('lightning_interval', 45);
    Object.assign(settings, changed);
    if (setting('ambient_seed', 271) !== seed) resetAmbientParticles();
    if (setting('lightning_interval', 45) !== strikeInterval) nextStrike = null;
    updateWind();
    refreshStorm();
}

function createMesh(system) {
    const capacity = system.capacity || budget;
    const vertices = new Float32Array(capacity * 4 * stride);
    const indices = new Uint16Array(capacity * 6);
    for (let i = 0; i < capacity; i++) {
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
            material: system.material
        }]
    });
    const layer = thisScene.createLayer({
        name: system.name, model, origin: '0 0 0', visible: true, parallaxDepth: '0 0'
    }, IScene.BEFORE);
    if (!layer) {
        thisScene.destroyModelData(model);
        return;
    }
    Object.assign(system, { vertices, model, layer });
}

function quad(buffer, index, x, y, ax, ay, bx, by, tint, alpha) {
    let offset = index * 4 * stride;
    for (let corner = 0; corner < 4; corner++) {
        const u = corner & 1;
        const v = corner >> 1;
        const side = 2 * u - 1;
        const end = 2 * v - 1;
        buffer[offset++] = x + side * ax + end * bx;
        buffer[offset++] = y + side * ay + end * by;
        buffer[offset++] = 0;
        buffer[offset++] = u;
        buffer[offset++] = v;
        buffer[offset++] = tint[0];
        buffer[offset++] = tint[1];
        buffer[offset++] = tint[2];
        buffer[offset++] = alpha;
    }
}

function rainVelocity(unit) {
    const speed = setting('rain_speed', 950) * unit;
    const angle = setting('rain_angle', 12) * radians;
    const flow = layerWind('rain');
    return {
        x: Math.sin(angle) * speed + flow.x * 450 * unit,
        y: Math.min(-speed * 0.25, -Math.cos(angle) * speed + flow.y * 175 * unit)
    };
}

function stepRain(p, width, height, pad, velocity, unit, dt, seed) {
    const drift = velocity.x * (height + 2 * pad) / -velocity.y;
    const left = -pad - Math.max(0, drift);
    const right = width + pad - Math.min(0, drift);
    p.x += velocity.x * dt * p.factor;
    p.y += velocity.y * dt * p.factor;
    if (!seed && shared.resonantCursor && shared.resonantCursor.applyPointerForce) {
        shared.resonantCursor.applyPointerForce(p, 'rain', width, height, unit, dt);
    }
    if (seed || p.y < -pad) {
        const depth = seed ? Math.random() * (height + 2 * pad) : Math.min(pad / 2, -pad - p.y);
        p.y = height + pad - depth;
        p.x = left + Math.random() * (right - left) + depth * velocity.x / -velocity.y;
        p.fvx = 0;
        p.fvy = 0;
    }
    // Rebalance offscreen particles after a direction change without moving any
    // streak that is still in view. These edges lie beyond the padded viewport.
    const offset = (height + pad - p.y) * velocity.x / -velocity.y;
    const span = right - left;
    if (p.x < left + offset) p.x += Math.ceil((left + offset - p.x) / span) * span;
    if (p.x > right + offset) p.x -= Math.ceil((p.x - right - offset) / span) * span;
}

function stepSnow(p, width, height, pad, flow, unit, dt, seed) {
    const drift = p.near ? 25 : 11;
    const fall = p.near ? 115 : 56;
    p.phase += dt * (p.near ? 2.2 : 1.4);
    p.x += (Math.sin(p.phase) * drift + flow.x * (p.near ? 148 : 85)) * unit * dt;
    p.y -= Math.max(18, fall * p.factor - flow.y * 28) * unit * dt;
    if (!seed && shared.resonantCursor && shared.resonantCursor.applyPointerForce) {
        shared.resonantCursor.applyPointerForce(p, 'snow', width, height, unit, dt);
    }
    if (seed || p.y < -pad) {
        p.x = -pad + Math.random() * (width + 2 * pad);
        p.y = height + pad - (seed ? Math.random() * (height + 2 * pad) : 0);
        p.fvx = 0;
        p.fvy = 0;
    }
    if (p.x < -pad) p.x += width + 2 * pad;
    if (p.x > width + pad) p.x -= width + 2 * pad;
}

function render(system, count, draw) {
    if (count === 0) {
        if (system.layer && system.layer.visible) {
            system.vertices.fill(0);
            system.particles.length = 0;
            system.layer.visible = false;
        }
        return;
    }
    if (!system.layer) createMesh(system);
    if (!system.layer) return;
    system.layer.visible = true;
    const oldCount = system.particles.length;
    system.particles.length = count;
    for (let i = 0; i < count; i++) {
        const fresh = i >= oldCount;
        if (fresh) {
            system.particles[i] = {
                x: 0, y: 0, near: system.near ?? (i % 3 === 0), phase: Math.random() * 2 * Math.PI,
                factor: 0.8 + Math.random() * 0.4
            };
        }
        draw(system.particles[i], i, fresh);
    }
    if (count < oldCount) system.vertices.fill(0, count * 4 * stride, oldCount * 4 * stride);
    system.model.applyData({ vertexBuffer: system.vertices });
}

function colorParts(color) {
    return typeof color === 'string' ? color.trim().split(/\s+/).map(Number) : [color.x, color.y, color.z];
}

export function update() {
    const raining = setting('rain_enabled', false);
    const snowing = seasonalSetting('snow_enabled', false);
    const splitSnow = settings.resonant_recipe_near_snow !== undefined;
    const nearDensity = splitSnow && setting('recipe_near_snow', true) ? setting('recipe_near_density', 0) : 0;
    const farDensity = splitSnow && setting('recipe_far_snow', true) ? setting('recipe_far_density', 0) : 0;
    if (!raining && !snowing && !ambientActive()) {
        render(rain, 0);
        render(snow, 0);
        render(nearSnow, 0);
        render(farSnow, 0);
        return false;
    }
    const { x: width, y: height } = engine.canvasSize;
    if (!(width > 0 && height > 0)) return false;
    const size = width + 'x' + height;
    if (size !== previousSize) {
        previousSize = size;
        for (const system of [rain, snow, nearSnow, farSnow]) {
            system.particles.length = 0;
            if (system.vertices) system.vertices.fill(0);
        }
        resetAmbientParticles();
    }
    const dt = Math.min(0.05, Math.max(0, engine.frametime));
    const unit = Math.min(width, height) / 1080;
    const screen = engine.screenResolution;
    const area = (screen && screen.x > 0 && screen.y > 0 ? screen.x * screen.y : width * height) / referenceArea;
    const flow = layerWind('snow');
    const velocity = rainVelocity(unit);
    const length = setting('rain_length', 30) * unit;
    const rainPad = 2 * length + 8 * unit;
    const snowPad = 14 * unit;
    // Reserve room for the longer slanted emitter. Use the rain angle alone for
    // allocation so a live wind change never adds or removes snowflakes.
    const slant = Math.abs(Math.tan(setting('rain_angle', 12) * radians));
    const coverage = 1 + slant * height / width;
    const wantedRain = raining ? 240 * area * coverage * setting('rain_density', 0.5) : 0;
    const wantedSnow = snowing ? 170 * area * (splitSnow ? nearDensity + farDensity : setting('snow_density', 0.65)) : 0;
    const limit = budget * setting('weather_quality', 1);
    const ambient = ambientDemand(area, limit);
    const total = wantedRain + wantedSnow + ambient.quads;
    const ratio = Math.min(1, (limit - ambient.reserved) / Math.max(1, total));
    const rainCount = Math.floor(wantedRain * ratio);
    const snowCount = Math.floor(wantedSnow * ratio);
    const magnitude = Math.hypot(velocity.x, velocity.y);
    const dx = velocity.x / magnitude;
    const dy = velocity.y / magnitude;
    const halfWidth = setting('rain_width', 1.6) * unit / 2;
    const tint = colorParts(setting('rain_tint', '0.72 0.83 1'));
    render(rain, rainCount, (p, i, fresh) => {
        stepRain(p, width, height, rainPad, velocity, unit, dt, fresh);
        const halfLength = length * p.factor / 2;
        quad(rain.vertices, i, p.x, p.y, -dy * halfWidth, dx * halfWidth,
            dx * halfLength, dy * halfLength, tint, 0.62 * p.factor);
    });
    const drawSnow = (system, count) => render(system, count, (p, i, fresh) => {
        stepSnow(p, width, height, snowPad, flow, unit, dt, fresh);
        const radius = (p.near ? 3.8 : 1.65) * p.factor * unit;
        quad(system.vertices, i, p.x, p.y, radius, 0, 0, radius, snowTint,
            (p.near ? 0.83 : 0.48) * p.factor);
    });
    if (splitSnow) {
        const nearCount = Math.floor(snowCount * nearDensity / (nearDensity + farDensity || 1));
        drawSnow(nearSnow, nearCount);
        drawSnow(farSnow, snowCount - nearCount);
    } else {
        drawSnow(snow, snowCount);
    }
    updateAmbient(ambient, ratio, width, height, unit, dt);
    return false;
}

const snowTint = [0.92, 0.96, 1];

export function destroy() {
    delete shared.resonantWeatherWind;
    for (const system of [rain, snow, nearSnow, farSnow]) {
        releaseMesh(system);
    }
    destroyAmbient();
}
