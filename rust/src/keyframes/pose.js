function creatorEase(mode, u) {
    if (mode === 'hold') return 0;
    return mode === 'ease_in_out' ? u * u * (3 - 2 * u) : u;
}

function creatorMix(keys, time, read) {
    if (!keys.length) return null;
    if (time <= keys[0].time_secs) return read(keys[0]);
    for (let i = 0; i + 1 < keys.length; i++) {
        const a = keys[i], b = keys[i + 1];
        if (time >= b.time_secs) continue;
        const span = b.time_secs - a.time_secs;
        const u = span > 1e-9 ? creatorEase(a.interpolation, (time - a.time_secs) / span) : 0;
        const from = read(a), to = read(b);
        return from.map((value, n) => value + (to[n] - value) * u);
    }
    return read(keys[keys.length - 1]);
}

// Offsets use the editor's directions: x to the right and y down.
function creatorPose() {
    const runtime = Math.max(0, Number(engine.runtime) || 0);
    const time = creatorTrack.looping && creatorTrack.duration_secs > 0
        ? runtime % creatorTrack.duration_secs : runtime;
    const scalar = key => [key.value];
    const offset = creatorMix(creatorTrack.position, time, key => [key.x, key.y]) || [0, 0];
    const scale = creatorMix(creatorTrack.scale, time, scalar);
    const opacity = creatorMix(creatorTrack.opacity, time, scalar);
    return { x: offset[0], y: offset[1], scale: scale ? scale[0] : 1, opacity: opacity ? opacity[0] : 1 };
}
