'use strict';
export function init() { return update(); }
export function update() {
    const height = Number(engine.userProperties.creator_lyrics_height);
    const canvas = engine.canvasSize;
    return new Vec3(canvas.x / 2, canvas.y * (isNaN(height) ? 14 : height) / 100, 0);
}
