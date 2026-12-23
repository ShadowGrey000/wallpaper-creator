function clockNow() {
    const current = shared.resonantKitTimeSource;
    if (current && current.frame === engine.runtime) return current;
    const date = new Date();
    const sample = {
        frame: engine.runtime, nowMs: date.getTime(), hours: date.getHours(),
        minutes: date.getMinutes(), seconds: date.getSeconds(), date,
        stopwatchStartedAt: shared.resonantKitStopwatchStartedAt ?? null
    };
    shared.resonantKitTimeSource = sample;
    return sample;
}

function clockProperty(key, fallback) {
    return engine.userProperties['resonant_' + key] ?? fallback;
}

function widgetAllowed(id) {
    return clockProperty(id + '_enabled', false) &&
        !(shared.resonantDynamic && shared.resonantDynamic.hidden);
}

function widgetPlace(id, width, height, dx = 0, dy = 0) {
    const canvas = engine.canvasSize;
    const screen = engine.screenResolution;
    const zoom = Math.max(screen.x / canvas.x, screen.y / canvas.y) || 1;
    const w = Math.min(canvas.x, screen.x / zoom);
    const h = Math.min(canvas.y, screen.y / zoom);
    const scale = Math.min(w / (width + 32), h / (height + 32),
        Math.min(w / 2560, h / 1440) * clockProperty(id + '_scale', 100) / 100);
    const anchor = clockProperty(id + '_anchor', 'center');
    const x = anchor.includes('left') ? -(w - width * scale) / 2 + 16 * scale :
        anchor.includes('right') ? (w - width * scale) / 2 - 16 * scale : 0;
    const y = anchor.includes('top') ? (h - height * scale) / 2 - 16 * scale :
        anchor.includes('bottom') ? -(h - height * scale) / 2 + 16 * scale : 0;
    thisLayer.scale = new Vec3(scale, scale, 1);
    thisLayer.origin = new Vec3(canvas.x / 2 + x + dx * scale, canvas.y / 2 + y + dy * scale, 0);
}

function clockPad(n) {
    return String(n).padStart(2, '0');
}

function widgetTime(hour, minute, second) {
    const full = clockProperty('clock_24h', true);
    const time = (full ? clockPad(hour) : String(hour % 12 || 12)) + ':' + clockPad(minute) +
        (clockProperty('clock_seconds', false) ? ':' + clockPad(second) : '');
    if (clockProperty('clock_digits', 'western') === 'arabic') {
        return '\u202d' + time.replace(/[0-9]/g, c => '٠١٢٣٤٥٦٧٨٩'[c]) + '\u202c' +
            (full ? '' : hour < 12 ? ' ص' : ' م');
    }
    return time + (full ? '' : hour < 12 ? ' AM' : ' PM');
}

function widgetDuration(seconds) {
    return clockPad(Math.floor(seconds / 60)) + ':' + clockPad(seconds % 60);
}

function clockFractions(sample, smooth, full) {
    const seconds = sample.seconds + (smooth ? sample.nowMs % 1000 / 1000 : 0);
    return [
        (sample.hours % (full ? 24 : 12) + sample.minutes / 60) / (full ? 24 : 12),
        (sample.minutes + (smooth ? seconds / 60 : 0)) / 60,
        seconds / 60
    ];
}

function progressFractions(date) {
    const y = date.getFullYear(), m = date.getMonth(), d = date.getDate();
    const fraction = (start, end) => Math.max(0, Math.min(1, (date - start) / (end - start)));
    return [fraction(new Date(y, m, d), new Date(y, m, d + 1)),
        fraction(new Date(y, 0, 1), new Date(y + 1, 0, 1))];
}
