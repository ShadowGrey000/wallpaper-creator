// The layer's own script sets its position and fitting scale. Give it back its
// own scale first, so the animated scale never feeds into the layout.
let creatorScale = null;

function creatorPlace(run) {
    if (creatorScale) thisLayer.scale = creatorScale;
    const base = run();
    const own = thisLayer.scale || { x: 1, y: 1, z: 1 };
    creatorScale = new Vec3(own.x, own.y, own.z);
    if (!base) return base;
    const pose = creatorPose();
    const size = thisLayer.size || { x: 0, y: 0 };
    const grow = (1 - pose.scale) / 2;
    const horizontal = thisLayer.horizontalalign, vertical = thisLayer.verticalalign;
    // Text grows from its aligned edge, and the editor scales around the middle.
    let x = base.x + (horizontal === 'left' ? 1 : horizontal === 'right' ? -1 : 0) * size.x * own.x * grow;
    let y = base.y + (vertical === 'bottom' ? 1 : vertical === 'top' ? -1 : 0) * size.y * own.y * grow;
    // A quote panel holds several layers that have to grow together.
    const panel = creatorShared && shared.resonantKitQuotePanel;
    if (panel && panel.visible) {
        x = panel.x + (base.x - panel.x) * pose.scale;
        y = panel.y + (base.y - panel.y) * pose.scale;
    }
    thisLayer.scale = new Vec3(own.x * pose.scale, own.y * pose.scale, own.z);
    return new Vec3(x + pose.x, y - pose.y, base.z);
}

export function init(value) { return creatorPlace(() => creatorBaseInit(value)); }
export function update(value) { return creatorPlace(() => creatorBaseUpdate(value)); }
