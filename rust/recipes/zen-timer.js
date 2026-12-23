export function init() {
    return update();
}

export function update() {
    return widgetAllowed('pomodoro') ? pomodoroText(Date.now(), action).replace(' · ', '\n') : '';
}

export function cursorClick() {
    if (action && widgetAllowed('pomodoro') && !clockProperty('widget_edit_mode', false)) {
        pomodoroClick(action, Date.now());
    }
}
