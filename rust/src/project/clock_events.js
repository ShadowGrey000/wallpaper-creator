let rowsSource;
let eventRows = [];

function calendarEvents(key) {
    const source = clockProperty('local_events_rows', '');
    if (source !== rowsSource) {
        rowsSource = source;
        eventRows = source.split(';').slice(0, 100).map(row => row.split('|').map(v => v.trim()))
            .filter(([date, label, color]) => /^(?:\d{4}-)?\d{2}-\d{2}$/.test(date) &&
                label && /^#[0-9a-f]{6}$/i.test(color));
    }
    return eventRows.filter(([date]) => date === key || date === key.slice(5));
}

function calendarGeometry(layer) {
    const view = shared.resonantKitCalendarView;
    const grid = shared.resonantCalendarGrid;
    if (!view || !grid || view.year !== grid.year || view.month !== grid.month ||
        !widgetAllowed('local_events') || !layer || !layer.visible) return null;
    const w = layer.size.x * layer.scale.x;
    const h = layer.size.y * layer.scale.y;
    if (!(w > 0 && h > 0)) return null;
    return {grid, w, h, left: layer.origin.x - w / 2, top: layer.origin.y + h / 2};
}
