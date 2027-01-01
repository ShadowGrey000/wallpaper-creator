let creatorTitle = '', creatorArtist = '';
let creatorPosition = 0, creatorAt = 0;
let creatorState = MediaPlaybackEvent.PLAYBACK_STOPPED;
let creatorLines = null;

// Players add notes such as "(Remastered 2011)" or "feat.", so compare the core of each name.
function creatorClean(text) {
    return String(text || '').toLowerCase()
        .replace(/\s*[([][^)\]]*[)\]]/g, ' ')
        .replace(/\s+(feat|ft)\.?\s.*$/, ' ')
        .replace(/\s+-\s+.*(remaster|version|edit|live|mix).*$/, ' ')
        .replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
}

function creatorFind() {
    const title = creatorClean(creatorTitle), artist = creatorClean(creatorArtist);
    creatorLines = null;
    if (!title) return;
    const named = creatorSongs.filter(song => creatorClean(song[1]) === title);
    const match = named.find(song => {
        const own = creatorClean(song[0]);
        return own && artist && (artist.includes(own) || own.includes(artist));
    }) || named.find(song => !song[0] || !artist);
    if (match) creatorLines = match[2];
}

function creatorNow() {
    const playing = creatorState === MediaPlaybackEvent.PLAYBACK_PLAYING;
    return creatorPosition + (playing ? engine.runtime - creatorAt : 0);
}

export function mediaPropertiesChanged(event) {
    if (event.title === creatorTitle && event.artist === creatorArtist) return;
    creatorTitle = event.title;
    creatorArtist = event.artist;
    creatorPosition = 0;
    creatorAt = engine.runtime;
    creatorFind();
}

export function mediaPlaybackChanged(event) {
    creatorPosition = creatorNow();
    creatorAt = engine.runtime;
    creatorState = event.state;
}

export function mediaTimelineChanged(event) {
    creatorPosition = Number(event.position) || 0;
    creatorAt = engine.runtime;
}

export function mediaStatusChanged(event) {
    if (!event.enabled) creatorState = MediaPlaybackEvent.PLAYBACK_STOPPED;
}

export function init() { return ''; }

export function update() {
    if (!creatorLines || creatorState === MediaPlaybackEvent.PLAYBACK_STOPPED) return '';
    const time = (creatorNow() + (Number(engine.userProperties.creator_lyrics_offset) || 0)) * 1000;
    let low = 0, high = creatorLines.length;
    while (low < high) {
        const middle = (low + high) >> 1;
        if (creatorLines[middle][0] <= time) low = middle + 1; else high = middle;
    }
    return low ? creatorLines[low - 1][1] : '';
}
