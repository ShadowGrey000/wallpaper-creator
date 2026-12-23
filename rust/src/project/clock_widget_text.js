let displayedKey;
let displayedText = '';

export function init() {
    applyUserProperties();
}

export function applyUserProperties() {
    displayedKey = undefined;
    if (widgetId === 'world_clocks') {
        const arabic = clockProperty('clock_digits', 'western') === 'arabic' ||
            /[\u0600-\u06ff]/.test(clockProperty('world_clocks_cities', ''));
        thisLayer.font = arabic ? 'fonts/resonant_kit/NotoSansArabic-Regular.ttf' : 'fonts/RobotoMono-Regular.ttf';
    }
}

export function update() {
    if (!widgetAllowed(widgetId)) return '';
    const sample = clockNow();
    const key = Math.floor(sample.nowMs / (widgetId === 'world_clocks' &&
        !clockProperty('clock_seconds', false) ? 60000 : 1000));
    if (widgetId === 'local_events') {
        const selection = shared.resonantCalendarSelection;
        const view = shared.resonantKitCalendarView;
        if (!view || !selection || view !== selection.view ||
            view.year !== selection.year || view.month !== selection.month) {
            shared.resonantCalendarSelection = null;
            return '';
        }
        const entries = calendarEvents(selection.key);
        const text = entries.slice(0, 5).map(([, label]) => '• ' + label.slice(0, 64));
        if (entries.length > 5) text.push('+' + (entries.length - 5) + ' more');
        return selection.key + '\n' + (text.join('\n') || 'No events');
    }
    if (widgetId === 'pomodoro') return pomodoroText(sample.nowMs, widgetPart);
    if (displayedKey === key) return displayedText;
    displayedKey = key;
    if (widgetId === 'world_clocks') displayedText = worldText(sample.nowMs);
    if (widgetId === 'countdown') displayedText = countdownText(sample.nowMs);
    if (widgetId === 'time_progress') {
        const format = clockProperty('time_progress_style', 'bars');
        const values = progressFractions(sample.date || new Date(sample.nowMs));
        const day = 'Day ' + Math.floor(values[0] * 100) + '%';
        const year = 'Year ' + Math.floor(values[1] * 100) + '%';
        displayedText = format === 'bars' ? day + '\n\n' + year : day + '\n' + year;
    }
    return displayedText;
}

export function cursorClick() {
    if (widgetId === 'pomodoro' && widgetPart && widgetAllowed(widgetId) &&
        !clockProperty('widget_edit_mode', false)) {
        (shared.resonantCursor = shared.resonantCursor || {}).widgetConsumedAt = engine.runtime;
        pomodoroClick(widgetPart, Date.now());
    }
}
