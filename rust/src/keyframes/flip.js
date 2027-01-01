// The digits and separators read this shared layout each frame, so moving it
// moves the whole flip clock.
function creatorFlip(result) {
    const clock = shared.resonantKitFlipClock;
    if (!result || !clock || !clock.layout) return result;
    const pose = creatorPose();
    const { cx, cy, scale, slotX, sepX, width, height } = clock.layout;
    const along = x => cx + (x - cx) * pose.scale + pose.x;
    clock.layout = {
        cx: cx + pose.x, cy: cy - pose.y, scale: scale * pose.scale,
        slotX: slotX.map(along), sepX: sepX.map(along),
        width: width * pose.scale, height: height * pose.scale
    };
    clock.opacity *= pose.opacity;
    thisLayer.origin = new Vec3(clock.layout.cx, clock.layout.cy, 0);
    thisLayer.size = new Vec2(clock.layout.width, clock.layout.height);
    return result;
}

export function init(value) { return creatorBaseInit(value); }
export function update(value) { return creatorFlip(creatorBaseUpdate(value)); }
