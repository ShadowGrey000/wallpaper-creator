// Every layer works the same answer out from the clock, so they stay in step
// without talking to each other. Video 0 is the main video below all others.
function creatorSetting(key, fallback) {
    const value = engine.userProperties['creator_videos_' + key];
    return value === undefined ? fallback : value;
}

function creatorTurn(now) {
    if (creatorSetting('mode', 'time') === 'turn') {
        const length = Math.max(1, Number(creatorSetting('minutes', 30)) || 30) * 60;
        const seconds = now.getTime() / 1000;
        const turn = Math.floor(seconds / length);
        return {
            active: turn % creatorCount,
            previous: (turn + creatorCount - 1) % creatorCount,
            elapsed: seconds - turn * length
        };
    }
    const time = now.getHours() * 3600 + now.getMinutes() * 60 + now.getSeconds() + now.getMilliseconds() / 1000;
    const starts = [];
    for (let i = 0; i < creatorCount; i++) {
        const match = /^\s*(\d{1,2}):(\d{2})\s*$/.exec(String(creatorSetting('start_' + i, '')));
        if (match) starts.push({ number: i, at: (Number(match[1]) % 24) * 3600 + Number(match[2]) * 60 });
    }
    if (!starts.length) return { active: 0, previous: 0, elapsed: Infinity };
    starts.sort((a, b) => a.at - b.at || a.number - b.number);
    let current = starts.length - 1;
    for (let i = 0; i < starts.length; i++) if (starts[i].at <= time) current = i;
    const previous = (current + starts.length - 1) % starts.length;
    return {
        active: starts[current].number,
        previous: starts[previous].number,
        elapsed: (time - starts[current].at + 86400) % 86400
    };
}

// The upper of two videos does the fading, so the lower one never shows through.
function creatorAlpha() {
    const turn = creatorTurn(new Date());
    const fade = Math.max(0, Number(creatorSetting('fade', 4)) || 0);
    const progress = fade > 0 ? Math.min(1, turn.elapsed / fade) : 1;
    if (creatorNumber === turn.active) return turn.active > turn.previous ? progress : 1;
    if (creatorNumber === turn.previous && progress < 1) return turn.previous > turn.active ? 1 - progress : 1;
    return 0;
}
