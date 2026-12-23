export function update() {
    return new Vec4(clockProperty('circular_clock_thickness', 8) / 100,
        clockProperty('circular_clock_gap', 4) / 100, clockProperty('circular_clock_angle', 0) / 360, 0);
}
