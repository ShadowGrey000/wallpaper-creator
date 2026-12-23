export function update() {
    const sample = clockNow();
    if (widgetId === 'analog_clock') {
        const smooth = clockProperty('analog_clock_smooth', false) && !clockProperty('reduced_motion', false);
        const f = clockFractions(sample, smooth, false);
        return new Vec4(f[0], f[1], f[2], 0);
    }
    if (widgetId === 'circular_clock') {
        const f = clockFractions(sample, false, clockProperty('clock_24h', true));
        return new Vec4(f[0], f[1], f[2], 1);
    }
    const p = progressFractions(sample.date || new Date(sample.nowMs));
    return new Vec4(p[0], p[1], 0, clockProperty('time_progress_style', 'bars') === 'rings' ? 2 : 3);
}
