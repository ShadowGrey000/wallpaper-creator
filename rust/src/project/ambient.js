const ambientMaterial = name => engine.registerAsset('materials/resonant_kit/weather_' + name + '.json', true);
const fireflies = { name: 'Fireflies', material: ambientMaterial('fireflies'), particles: [], seed: 1 };
const embers = { name: 'Embers and sparks', material: ambientMaterial('embers'), particles: [], seed: 2, carry: 0 };
const leaves = { name: 'Falling leaves', material: ambientMaterial('leaves'), particles: [], seed: 3 };
const petals = { name: 'Falling petals', material: ambientMaterial('petals'), particles: [], seed: 4 };
const rays = { name: 'Light rays', material: ambientMaterial('rays'), capacity: 1 };
const flash = { name: 'Lightning glow', material: ambientMaterial('lightning'), capacity: 1, seed: 5 };
const pale = [1, 0.94, 0.83];
const stormWhite = [0.83, 0.90, 1];
let rayDrift = 0;
let thunderSound;
let nextStrike = null;
let strikeAge = null;
let thunderDelay = null;

function releaseMesh(system) {
    if (system.layer) thisScene.destroyLayer(system.layer);
    if (system.model) thisScene.destroyModelData(system.model);
    system.layer = system.model = system.vertices = null;
    system.drawn = 0;
}

function resetAmbientParticles() {
    for (const system of [fireflies, embers, leaves, petals]) {
        system.particles.length = 0;
        system.carry = 0;
        system.randomState = undefined;
    }
}

function randomFor(system) {
    if (system.randomState === undefined)
        system.randomState = setting('ambient_seed', 271) + system.seed * 1009;
    system.randomState = (Math.imul(system.randomState, 1664525) + 1013904223) >>> 0;
    return system.randomState / 4294967296;
}

function foliageStyle() {
    if (setting('foliage_enabled', false)) return setting('foliage_type', 'leaf');
    const dynamic = shared.resonantDynamic;
    return dynamic && dynamic.seasonal.foliage;
}

function rayOpacity() {
    const manual = setting('rays_enabled', false) ? setting('rays_opacity', 0.24) : 0;
    const dynamic = shared.resonantDynamic;
    return Math.max(manual, dynamic && !dynamic.hidden ? dynamic.idle : 0);
}

function ambientActive() {
    return seasonalSetting('fireflies_enabled', false) || setting('embers_enabled', false)
        || foliageStyle() || rayOpacity() > 0
        || setting('lightning_enabled', false)
        || [fireflies, embers, leaves, petals, rays, flash].some(system => system.layer);
}

function ambientDemand(area, limit) {
    const sparksOn = setting('embers_enabled', false);
    const rate = sparksOn ? setting('embers_rate', 9) * area : 0;
    const lifetime = setting('embers_lifetime', 3);
    const trails = setting('embers_trails', false);
    const slots = trails ? 2 : 1;
    // Keep draining particles within the cap before assigning slots to new
    // emissions. Only a smaller quality budget can force an early removal.
    const drainingEmbers = sparksOn && rate === 0;
    const emberCount = !sparksOn ? 0 : drainingEmbers
        ? Math.min(embers.particles.length, Math.floor(limit / slots))
        : Math.max(embers.particles.length, Math.ceil(rate * lifetime));
    const fireflyCount = seasonalSetting('fireflies_enabled', false) ? setting('fireflies_count', 32) : 0;
    const foliage = foliageStyle();
    const selected = foliage === 'petal' ? petals : leaves;
    const retiring = selected === leaves ? petals : leaves;
    const emberReserve = drainingEmbers ? emberCount * slots : 0;
    const retiringCount = foliage
        ? Math.min(retiring.particles.length, Math.floor(limit - emberReserve)) : 0;
    const foliageCount = foliage ? Math.ceil(setting('foliage_count', 26) * area) : 0;
    return { rate, lifetime, trails, emberCount, drainingEmbers, fireflyCount, selected,
        foliageCount, retiring, retiringCount, reserved: emberReserve + retiringCount,
        quads: fireflyCount + (drainingEmbers ? 0 : emberCount * slots) + foliageCount };
}

function uploadAmbient(system, count, draw) {
    if (count === 0) {
        releaseMesh(system);
        return;
    }
    if (!system.layer) createMesh(system);
    if (!system.layer) return;
    draw();
    if (count < system.drawn)
        system.vertices.fill(0, count * 4 * stride, system.drawn * 4 * stride);
    system.drawn = count;
    system.model.applyData({ vertexBuffer: system.vertices });
}

function smooth(value) {
    const t = Math.max(0, Math.min(1, value));
    return t * t * (3 - 2 * t);
}

function updateFireflies(count, width, height, unit, dt) {
    const list = fireflies.particles;
    if (list.length > count) list.length = count;
    while (list.length < count) {
        const rand = () => randomFor(fireflies);
        list.push({ x: rand() * width, y: rand() * height, phase: rand() * 2 * Math.PI,
            pulse: rand() * 2 * Math.PI, speed: 0.5 + rand() * 0.65, age: 0 });
    }
    const radius = setting('fireflies_radius', 12) * unit;
    const glow = setting('fireflies_glow', 0.65);
    const tint = colorParts(setting('fireflies_tint', '0.83 1 0.43'));
    const flow = layerWind('fireflies');
    const fade = Math.max(radius * 1.5, 35 * unit);
    uploadAmbient(fireflies, list.length, () => {
        for (let i = 0; i < list.length; i++) {
            const p = list[i];
            p.age += dt;
            p.phase += dt * p.speed;
            p.pulse += dt * (0.8 + p.speed);
            p.x += dt * unit * (Math.cos(p.phase) * 21 + flow.x * 32);
            p.y += dt * unit * (Math.sin(p.phase * 1.25) * 14 + flow.y * 24);
            if (shared.resonantCursor && shared.resonantCursor.applyPointerForce) {
                shared.resonantCursor.applyPointerForce(p, 'fireflies', width, height, unit, dt);
            }
            if (p.x < 0) p.x += width;
            if (p.x > width) p.x -= width;
            if (p.y < 0) p.y += height;
            if (p.y > height) p.y -= height;
            const edge = Math.min(p.x, width - p.x, p.y, height - p.y);
            const pulse = 0.22 + 0.78 * (0.5 + 0.5 * Math.sin(p.pulse)) ** 2;
            quad(fireflies.vertices, i, p.x, p.y, radius, 0, 0, radius, tint,
                glow * pulse * smooth(edge / fade) * smooth(p.age));
        }
    });
}

function updateEmbers(options, count, ratio, width, height, unit, dt) {
    const list = embers.particles;
    for (let i = list.length - 1; i >= 0; i--) {
        list[i].age += dt;
        if (list[i].age >= list[i].life) list.splice(i, 1);
    }
    if (list.length > count) list.length = count;
    const rate = options.rate * ratio;
    embers.carry = rate > 0 ? embers.carry + rate * dt : 0;
    const incoming = Math.min(count - list.length, Math.floor(embers.carry));
    embers.carry %= 1;
    const zone = setting('embers_zone', 0.7);
    const center = setting('embers_zone_center', 0.5);
    const left = Math.max(0, Math.min(1 - zone, center - zone / 2));
    const zoneHeight = setting('embers_zone_height', 0.08);
    const flow = layerWind('embers');
    const tint = colorParts(setting('embers_tint', '1 0.47 0.16'));
    for (let i = 0; i < incoming; i++) {
        const rand = () => randomFor(embers);
        list.push({ x: width * (left + rand() * zone), y: height * zoneHeight * rand(),
            age: 0, life: options.lifetime, phase: rand() * 2 * Math.PI,
            speed: 68 + rand() * 115, radius: 2 + rand() * 4 });
    }
    const layersPerParticle = options.trails ? 2 : 1;
    uploadAmbient(embers, list.length * layersPerParticle, () => {
        for (let i = 0; i < list.length; i++) {
            const p = list[i];
            const vx = (Math.sin(p.phase + p.age * 2) * 30 + flow.x * 75) * unit;
            const vy = (p.speed + flow.y * 42) * unit;
            p.x += vx * dt;
            p.y += vy * dt;
            if (shared.resonantCursor && shared.resonantCursor.applyPointerForce) {
                shared.resonantCursor.applyPointerForce(p, 'embers', width, height, unit, dt);
            }
            const remaining = 1 - p.age / p.life;
            const radius = p.radius * remaining * unit;
            const alpha = smooth(p.age * 8) * remaining ** 2;
            const j = i * layersPerParticle;
            quad(embers.vertices, j, p.x, p.y, radius, 0, 0, radius, tint, alpha);
            if (options.trails) {
                const trailTime = Math.min(0.10, p.age);
                const ax = -vy / Math.hypot(vx, vy) * radius * 0.5;
                const ay = vx / Math.hypot(vx, vy) * radius * 0.5;
                const bx = vx * trailTime / 2;
                const by = vy * trailTime / 2;
                quad(embers.vertices, j + 1, p.x - bx, p.y - by, ax, ay, bx, by, tint, alpha * 0.48);
            }
        }
    });
}

function updateFoliage(system, count, emitting, width, height, unit, dt) {
    const list = system.particles;
    for (let i = list.length - 1; i >= 0; i--) {
        list[i].age += dt;
        if (list[i].age >= list[i].life || list[i].y < -28 * unit) list.splice(i, 1);
    }
    if (list.length > count) list.length = count;
    const tint = setting('foliage_tint_override', false)
        ? colorParts(setting('foliage_tint', '1 1 1'))
        : system === leaves ? [0.91, 0.49, 0.14] : [1, 0.57, 0.74];
    const pad = 32 * unit;
    const seeded = emitting && !system.layer && list.length === 0;
    while (emitting && list.length < count) {
        const rand = () => randomFor(system);
        list.push({ x: rand() * width, y: seeded ? rand() * height : height + pad,
            age: 0, life: 9 + rand() * 9, phase: rand() * 2 * Math.PI,
            depth: 0.35 + rand() * 0.65, spin: (rand() - 0.5) * 2.8, tint });
    }
    const flow = layerWind('foliage');
    uploadAmbient(system, list.length, () => {
        for (let i = 0; i < list.length; i++) {
            const p = list[i];
            const flutter = Math.sin(p.phase + p.age * 3);
            p.x += dt * unit * (flutter * 45 + flow.x * 170) * p.depth;
            p.y -= dt * unit * Math.max(12, 105 - flow.y * 65) * p.depth;
            if (shared.resonantCursor && shared.resonantCursor.applyPointerForce) {
                shared.resonantCursor.applyPointerForce(p, 'foliage', width, height, unit, dt);
            }
            if (p.x < -pad) p.x += width + 2 * pad;
            if (p.x > width + pad) p.x -= width + 2 * pad;
            const roll = p.phase + p.spin * p.age + flutter * 0.3;
            const r = (system === leaves ? 15 : 11) * p.depth * unit;
            const w = r * (0.20 + 0.54 * Math.abs(Math.cos(p.phase + p.age * 2)));
            const opacity = 0.88 * p.depth * smooth(p.age * 2) * smooth(p.life - p.age);
            quad(system.vertices, i, p.x, p.y, w * Math.cos(roll), w * Math.sin(roll),
                -r * Math.sin(roll), r * Math.cos(roll), emitting ? tint : p.tint, opacity);
            if (emitting) p.tint = tint;
        }
    });
}

function drawRays(width, height, dt) {
    const opacity = rayOpacity();
    const drift = setting('rays_drift', 0.1);
    if (opacity > 0) rayDrift = (rayDrift + dt * drift) % (2 * Math.PI);
    uploadAmbient(rays, opacity > 0 ? 1 : 0, () => {
        const diagonal = Math.hypot(width, height);
        const x = width * setting('rays_origin_x', 0.15);
        const y = height * setting('rays_origin_y', 1);
        const angle = (setting('rays_angle', -42) + 3 * Math.sin(rayDrift)) * radians;
        const spread = Math.tan(setting('rays_spread', 36) * radians / 2);
        const dx = Math.cos(angle);
        const dy = Math.sin(angle);
        quad(rays.vertices, 0, width / 2, height / 2, width / 2, 0, 0, height / 2, pale, opacity);
        // Project the whole canvas into the fan's coordinates. The quad only
        // clips at the viewport boundary, even for an origin on a corner.
        for (let i = 0; i < 4; i++) {
            const at = i * stride;
            const px = rays.vertices[at] - x;
            const py = rays.vertices[at + 1] - y;
            rays.vertices[at + 3] = (-dy * px + dx * py) / (diagonal * spread);
            rays.vertices[at + 4] = (dx * px + dy * py) / diagonal;
        }
    });
}

function thunderAllowed() {
    return setting('lightning_enabled', false) && setting('thunder_enabled', false)
        && !setting('thunder_mute', false) && setting('thunder_volume', 25) > 0;
}

function refreshStorm() {
    if (!setting('lightning_enabled', false)) {
        nextStrike = strikeAge = null;
        releaseMesh(flash);
    }
    if (!thunderAllowed()) {
        thunderDelay = null;
        if (thunderSound && thunderSound.isPlaying()) thunderSound.stop();
    }
    if (thunderSound && thunderSound.isPlaying())
        thunderSound.volume = setting('thunder_volume', 25) / 100;
}

function updateStorm(width, height, dt) {
    if (!setting('lightning_enabled', false)) return;
    if (nextStrike === null) {
        const minimum = setting('lightning_interval', 45);
        nextStrike = minimum * (1 + randomFor(flash));
    }
    nextStrike -= dt;
    if (nextStrike <= 0) {
        nextStrike = null;
        strikeAge = 0;
        if (thunderAllowed()) thunderDelay = setting('thunder_delay', 2);
    }
    if (thunderDelay !== null) {
        thunderDelay -= dt;
        if (thunderDelay <= 0) {
            thunderDelay = null;
            if (thunderSound && thunderAllowed()) {
                thunderSound.stop();
                thunderSound.volume = setting('thunder_volume', 25) / 100;
                thunderSound.play();
            }
        }
    }
    if (strikeAge === null) return;
    const duration = 1.1;
    const envelope = smooth(strikeAge / 0.23) * smooth((duration - strikeAge) / 0.87);
    const strength = setting('lightning_strength', 0.09) * envelope;
    uploadAmbient(flash, strikeAge < duration ? 1 : 0, () => {
        quad(flash.vertices, 0, width / 2, height / 2, width / 2, 0, 0, height / 2, stormWhite, strength);
    });
    strikeAge = strikeAge < duration ? strikeAge + dt : null;
}

function updateAmbient(options, ratio, width, height, unit, dt) {
    updateFireflies(Math.floor(options.fireflyCount * ratio), width, height, unit, dt);
    const emberCount = options.drainingEmbers ? options.emberCount : Math.floor(options.emberCount * ratio);
    updateEmbers(options, emberCount, ratio, width, height, unit, dt);
    updateFoliage(options.retiring, options.retiringCount, false, width, height, unit, dt);
    updateFoliage(options.selected, Math.floor(options.foliageCount * ratio), true,
        width, height, unit, dt);
    drawRays(width, height, dt);
    updateStorm(width, height, dt);
}

function destroyAmbient() {
    for (const system of [fireflies, embers, leaves, petals, rays, flash]) releaseMesh(system);
    if (thunderSound && thunderSound.isPlaying()) thunderSound.stop();
}
