const mono = 'fonts/RobotoMono-Regular.ttf';
const arabic = 'fonts/resonant_kit/NotoSansArabic-Regular.ttf';
let lastFont;
let lastViewport;
let lastMinute;
let lastText;

if (theme === 10) {
    engine.registerAsset(mono);
    engine.registerAsset(arabic);
}

export function init() {
    return update();
}

export function update() {
    const localized = theme === 10 && engine.userProperties.resonant_terminal_digits === 'arabic';
    const font = localized ? arabic : mono;
    if (lastFont !== font) {
        thisLayer.font = font;
        lastFont = font;
    }

    const c = engine.canvasSize;
    const d = engine.screenResolution;
    const key = [c.x, c.y, d.x, d.y].join();
    if (key !== lastViewport) {
        lastViewport = key;
        const zoom = Math.max(d.x / c.x, d.y / c.y) || 1;
        const w = Math.min(c.x, d.x / zoom);
        const h = Math.min(c.y, d.y / zoom);
        const s = Math.min(w / 960, h / 540);
        let x = c.x / 2;
        let y = c.y / 2;
        if (theme === 10) {
            x -= w / 2 - 80 * s;
            y += (dateLine ? -61 : 34) * s;
        } else if (theme === 11) {
            x += w / 2 - 36 * s;
            y -= h / 2 - 44 * s;
        } else if (dateLine) {
            y -= 42 * s;
        }
        thisLayer.scale = new Vec3(s, s, 1);
        thisLayer.origin = new Vec3(x, y, 0);
    }

    const current = new Date();
    const minute = Math.floor(current.getTime() / 60000);
    const keyText = minute + ':' + localized;
    if (keyText !== lastMinute) {
        lastMinute = keyText;
        const pad = n => String(n).padStart(2, '0');
        const text = dateLine ? [current.getFullYear(), pad(current.getMonth() + 1), pad(current.getDate())].join('-')
            : pad(current.getHours()) + ':' + pad(current.getMinutes());
        // Wallpaper Engine reverses these Arabic-Indic numeric runs before drawing.
        // Supply the fixed numeric fields in reverse so the display keeps HH:MM and YYYY-MM-DD.
        lastText = localized ? [...text].reverse().join('').replace(/[0-9]/g, c => '٠١٢٣٤٥٦٧٨٩'[c]) : text;
    }
    return lastText;
}
