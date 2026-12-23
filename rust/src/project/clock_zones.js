const formatters = new Map();

function zoneParts(ms, zone) {
    if (zone === 'local') {
        const d = new Date(ms);
        return [d.getFullYear(), d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds()];
    }
    const offset = /^(?:UTC|UTC([+-])(0\d|1[0-4]):([0-5]\d))$/.exec(zone);
    if (offset && !(offset[2] === '14' && offset[3] !== '00')) {
        const minutes = offset[1] ? (Number(offset[2]) * 60 + Number(offset[3])) * (offset[1] === '-' ? -1 : 1) : 0;
        const d = new Date(ms + minutes * 60000);
        return [d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds()];
    }
    try {
        if (!formatters.has(zone)) {
            if (formatters.size >= 24) formatters.clear();
            formatters.set(zone, new Intl.DateTimeFormat('en-GB', {
                timeZone: zone, calendar: 'gregory', numberingSystem: 'latn', hourCycle: 'h23',
                year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric',
                minute: 'numeric', second: 'numeric'
            }));
        }
        const parts = {};
        for (const p of formatters.get(zone).formatToParts(new Date(ms))) parts[p.type] = Number(p.value);
        return [parts.year, parts.month, parts.day, parts.hour, parts.minute, parts.second];
    } catch (_) {
        return null;
    }
}

function clockRows(text, limit) {
    return text.split(';').map(row => row.trim()).filter(Boolean).slice(0, limit)
        .map(row => row.split('|').map(field => field.trim()));
}

function worldText(now) {
    const rows = clockRows(clockProperty('world_clocks_cities', ''), 8);
    return rows.map(([name, zone, fallback]) => {
        if (!name || !zone) return '';
        let actual = zone;
        let parts = zoneParts(now, actual);
        if (!parts && fallback && /^UTC/.test(fallback)) {
            actual = fallback;
            parts = zoneParts(now, actual);
        }
        const fixed = /^UTC(?:[+-]|$)/.test(actual);
        return name.slice(0, 40) + '  ' + (parts ?
            widgetTime(parts[3], parts[4], parts[5]) + (fixed ? ' · ' + actual + ' fixed' : '') :
            'Time zone unavailable');
    }).filter(Boolean).join('\n') || 'No cities configured';
}

function countdownTarget(text, zone) {
    const match = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2})$/.exec(text);
    if (!match) return null;
    const [y, m, d, h, min] = match.slice(1).map(Number);
    const wall = Date.UTC(y, m - 1, d, h, min);
    const valid = new Date(wall);
    if (y < 1900 || y > 2199 || m !== valid.getUTCMonth() + 1 || d !== valid.getUTCDate() ||
        h !== valid.getUTCHours() || min !== valid.getUTCMinutes()) return null;

    // Sample offsets around the target to resolve both sides of an offset change.
    // Pick the earlier occurrence of an overlap and reject skipped wall times.
    let first = Infinity;
    for (const delta of [-172800000, 0, 172800000]) {
        const candidate = wall + delta;
        const parts = zoneParts(candidate, zone);
        if (!parts) return null;
        const local = Date.UTC(parts[0], parts[1] - 1, parts[2], parts[3], parts[4], parts[5]);
        const instant = wall - (local - candidate);
        const roundtrip = zoneParts(instant, zone);
        if (roundtrip && roundtrip.slice(0, 5).join() === [y, m, d, h, min].join()) {
            first = Math.min(first, instant);
        }
    }
    return Number.isFinite(first) ? first : null;
}

let lastTargetKey;
let lastTarget;

function countdownText(now) {
    const label = clockProperty('countdown_label', 'Countdown').slice(0, 80);
    const text = clockProperty('countdown_target', '');
    const zone = clockProperty('countdown_zone', 'local');
    const key = text + '|' + zone;
    if (key !== lastTargetKey) {
        lastTargetKey = key;
        lastTarget = countdownTarget(text, zone);
    }
    if (lastTarget === null) return label + '\n' + (text ? 'Target date, time or zone unavailable' : 'No target configured');
    const remaining = Math.max(0, Math.ceil((lastTarget - now) / 1000));
    if (!remaining) return clockProperty('countdown_show_zero', true) ?
        label + '\n' + (clockProperty('countdown_zero_message', 'Time is up').slice(0, 80) || '00:00') : '';
    const days = Math.floor(remaining / 86400);
    return label + '\n' + (days ? days + 'd ' : '') +
        clockPad(Math.floor(remaining / 3600) % 24) + ':' + widgetDuration(remaining % 3600);
}
