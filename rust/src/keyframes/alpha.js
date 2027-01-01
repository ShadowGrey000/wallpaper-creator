function creatorFade(base) {
    return (Number.isFinite(Number(base)) ? Number(base) : 1) * creatorPose().opacity;
}

export function init(value) { return creatorFade(creatorBaseInit(value)); }
export function update(value) { return creatorFade(creatorBaseUpdate(value)); }
