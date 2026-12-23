function clockPresentation(text, now, stopwatch) {
    if (stopwatch) {
        shared.resonantClockMotion = null;
        return text;
    }
    const p = engine.userProperties;
    const mode = p.resonant_clock_digit_motion || 'instant';
    const separator = p.resonant_clock_separator || 'legacy';
    const glyphs = {dots: '·', line: '|', custom: Array.from(p.resonant_clock_custom_separator || ':')[0]};
    const glyph = glyphs[separator] || ':';
    const cycle = !p.resonant_reduced_motion && p.resonant_clock_separator_blink && Math.floor(now / 500) % 2;
    const signature = [p.resonant_clock_seconds, p.resonant_clock_digits, p.resonant_clock_24h, mode].join();
    const previous = shared.resonantClockMotion;
    if (!previous || previous.value !== text || previous.signature !== signature) {
        const changed = previous && previous.signature === signature && !p.resonant_reduced_motion &&
            engine.runtime - previous.seen < 0.5;
        shared.resonantClockMotion = {value: text, signature, at: changed ? engine.runtime : -1};
    }
    shared.resonantClockMotion.seen = engine.runtime;
    if (p.resonant_clock_digits === 'arabic' && (separator !== 'legacy' || p.resonant_clock_separator_blink)) {
        // The legacy formatter reverses the numeric run for its colon shaping.
        // Explicit LTR order keeps neutral custom separators between their digit pairs.
        return text.replace(/[٠-٩:]+/, run => '\u202d' + [...run].reverse().join('')
            .replace(/:/g, cycle ? ' ' : glyph) + '\u202c');
    }
    return text.replace(/:/g, cycle ? ' ' : glyph);
}

export function update() {
    const p = engine.userProperties;
    const state = shared.resonantClockMotion;
    const mode = ({roll: 1, slide: 2, fade: 3, glitch: 4})[p.resonant_clock_digit_motion] || 0;
    const t = !state || state.at < 0 || p.resonant_reduced_motion ? 1 :
        Math.max(0, Math.min(1, (engine.runtime - state.at) / 0.28));
    return new Vec4(mode, t, 0, 0);
}
