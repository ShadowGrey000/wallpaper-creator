export function cursorClick(event) {
    if (!event || !event.worldPosition || clockProperty('widget_edit_mode', false)) return;
    const box = calendarGeometry(thisLayer);
    if (!box) return;
    (shared.resonantCursor = shared.resonantCursor || {}).widgetConsumedAt = engine.runtime;
    const p = event.worldPosition;
    const x = Math.floor((p.x - box.left) * 7 / box.w);
    const y = Math.floor((box.top - p.y) * box.grid.rows / box.h);
    const cell = box.grid.cells.find(cell => cell.column === x && (cell.row === y || cell.subRow === y));
    shared.resonantCalendarSelection = cell ? {
        key: cell.key, view: shared.resonantKitCalendarView, year: box.grid.year, month: box.grid.month
    } : null;
}
