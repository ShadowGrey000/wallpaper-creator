function pomodoroDuration(phase) {
    const defaults = {work: 25, short: 5, long: 15};
    return Math.max(1, Math.min(180, clockProperty('pomodoro_' + phase, defaults[phase]))) * 60000;
}

function pomodoroState(now) {
    const settings = ['work', 'short', 'long'].map(pomodoroDuration).concat(clockProperty('pomodoro_cycles', 4)).join();
    let state = shared.resonantPomodoro;
    if (!state || state.settings !== settings) {
        state = {settings, phase: 'work', cycle: 0, completed: 0, deadline: null,
            remaining: pomodoroDuration('work'), status: 'ready'};
        shared.resonantPomodoro = state;
    }
    if (state.deadline !== null) {
        state.remaining = Math.max(0, state.deadline - now);
        if (state.remaining === 0) {
            state.deadline = null;
            state.status = 'complete';
            state.completed++;
            if (state.phase === 'work') state.cycle++;
        }
    }
    return state;
}

function pomodoroNext(s) {
    const cycles = Math.max(1, Math.round(clockProperty('pomodoro_cycles', 4)));
    if (s.phase === 'work') {
        s.phase = s.cycle >= cycles ? 'long' : 'short';
    } else {
        if (s.phase === 'long') s.cycle = 0;
        s.phase = 'work';
    }
    s.status = 'ready';
    s.deadline = null;
    s.remaining = pomodoroDuration(s.phase);
}

function pomodoroClick(action, now) {
    const s = pomodoroState(now);
    if (action === 'reset') {
        shared.resonantPomodoro = null;
    } else if (action === 'skip') {
        if (s.phase === 'work' && s.status !== 'complete') s.cycle++;
        pomodoroNext(s);
    } else if (s.status === 'complete') {
        pomodoroNext(s);
    } else if (s.deadline === null) {
        s.deadline = now + s.remaining;
        s.status = 'running';
    } else {
        s.deadline = null;
        s.status = 'paused';
    }
}

function pomodoroText(now, part) {
    const s = pomodoroState(now);
    if (part === 'primary') {
        return {running: 'Pause', paused: 'Resume', complete: 'Next', ready: 'Start'}[s.status];
    }
    if (part === 'skip') return 'Skip';
    if (part === 'reset') return 'Reset';
    const name = {work: 'Work', short: 'Short break', long: 'Long break'}[s.phase];
    return name + '  ' + widgetDuration(Math.ceil(s.remaining / 1000)) +
        (s.status === 'complete' ? ' · Complete' : s.status === 'paused' ? ' · Paused' : '');
}
