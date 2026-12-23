let calendarGrid;

export function update() {
    if (!calendarGrid) calendarGrid = thisScene.getLayer('Resonant Kit - Calendar days');
    const box = calendarGeometry(calendarGrid);
    if (!box) return false;
    const cell = box.grid.cells.find(cell => cell.gregDay === markerDay);
    if (!cell) return false;
    const entries = calendarEvents(cell.key);
    const entry = entries[markerIndex];
    if (!entry) return false;
    const scale = calendarGrid.scale.x;
    const x = box.left + box.w * (cell.column + 0.77 + markerIndex * 0.12) / 7;
    const y = box.top - box.h * (cell.row + 0.29) / box.grid.rows;
    thisLayer.origin = new Vec3(x, y, 0);
    thisLayer.scale = new Vec3(scale, scale, 1);
    const hex = entry[2];
    thisLayer.color = new Vec3(parseInt(hex.slice(1, 3), 16) / 255,
        parseInt(hex.slice(3, 5), 16) / 255, parseInt(hex.slice(5), 16) / 255);
    return true;
}
