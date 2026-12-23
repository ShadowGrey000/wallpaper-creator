let lastLayout;
export function update() {
    const visible = widgetAllowed(widgetId);
    if (visible) {
        const c = engine.canvasSize, s = engine.screenResolution;
        const key = [c.x, c.y, s.x, s.y, clockProperty(widgetId + '_anchor', 'center'),
            clockProperty(widgetId + '_scale', 100)].join();
        if (key !== lastLayout) {
            lastLayout = key;
            widgetPlace(widgetId, widgetWidth, widgetHeight, widgetX, widgetY);
        }
    }
    return visible && (widgetId !== 'local_events' || Boolean(shared.resonantCalendarSelection));
}
