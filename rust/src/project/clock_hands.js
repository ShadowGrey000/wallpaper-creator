export function update() {
    const markings = clockProperty('analog_clock_markings', 'hours');
    return new Vec4(clockProperty('analog_clock_hour_length', 50) / 100,
        clockProperty('analog_clock_minute_length', 70) / 100,
        clockProperty('analog_clock_second_length', 82) / 100,
        markings === 'minutes' ? 60 : markings === 'hours' ? 12 : 0);
}
