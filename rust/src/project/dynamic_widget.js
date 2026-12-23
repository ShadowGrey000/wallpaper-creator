let creatorNear = false;
let creatorOpacity = 1;

function creatorProximity(value) {
    const state = shared.resonantDynamic;
    const pointer = state && state.pointer;
    const p = engine.userProperties;
    const clickable = /*CREATOR_CLICKABLE*/;
    if (!state || !state.smart || clickable) {
        creatorNear = false;
        creatorOpacity = 1;
        return value;
    }
    const size = thisLayer.size || { x: /*CREATOR_WIDTH*/, y: /*CREATOR_HEIGHT*/ };
    const position = thisLayer.origin;
    const scale = thisLayer.scale;
    if (pointer && position && scale) {
        const dx = Math.max(0, Math.abs(pointer.x - position.x) - Math.abs(size.x * scale.x) / 2);
        const dy = Math.max(0, Math.abs(pointer.y - position.y) - Math.abs(size.y * scale.y) / 2);
        const boundary = state.radius + (creatorNear ? Math.max(16, state.radius * 0.3) : 0);
        creatorNear = Math.hypot(dx, dy) <= boundary;
    } else {
        creatorNear = false;
    }
    const target = creatorNear ? 0.12 : 1;
    const step = Math.max(0, Math.min(0.1, engine.frametime)) / 0.25;
    creatorOpacity += Math.max(-step, Math.min(step, target - creatorOpacity));
    return value * creatorOpacity;
}
