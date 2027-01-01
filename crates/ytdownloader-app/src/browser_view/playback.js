// Retain a bounded prefix of clear MSE appends so a user can start saving
// after playback begins. Never expose a native IPC or filesystem API.
(() => {
    // Playlist following works even on native HLS players without MediaSource.
    let following, nextHandle = 0;
    const handles = new WeakMap();
    // A handle identifies both the element and its current source. Never
    // broadcast a signed media URL to locate an embedded player.
    Object.defineProperty(window, "__ytdHandle", { value(video) {
        const src = video.currentSrc;
        if (!src || video.localName !== "video") return 0;
        if (handles.get(video)?.src !== src)
            handles.set(video, {src, id: ++nextHandle});
        return handles.get(video).id;
    }});
    function accelerate(video) {
        for (const rate of [20, 16, 12, 8, 4, 2, 1]) {
            try {
                video.playbackRate = rate;
                if (video.playbackRate === rate) return rate;
            } catch (_) {}
        }
        throw new Error("No supported rate");
    }
    function restore(owner) {
        if (!following || following.owner !== owner) return;
        const {video, muted, rate, paused, time, src} = following;
        following = undefined;
        if (paused && video.currentSrc === src) { video.pause(); video.currentTime = time; }
        video.muted = muted;
        video.playbackRate = rate;
    }
    window.addEventListener("pagehide", () => restore(following?.owner));
    function follow(action, id, owner, position) {
        if (action === "restore") { restore(owner); return {}; }
        if (action === "seen") {
            if (!following || following.owner !== owner || following.video.currentSrc !== following.src ||
                following.video.mediaKeys || following.video.webkitKeys) return null;
            const batch = window.__ytdSeen();
            const v = following.video;
            if (Number.isFinite(position) && position >= 0 && !batch.more && !batch.entries.length &&
                v.currentTime > position + 0.25 && following.seek !== position) {
                following.seek = position;
                v.currentTime = position;
                v.play().catch(() => restore(owner));
            }
            return {...batch, rate:v.playbackRate, ended:v.ended};
        }
        if (action !== "follow" || following || active || !id) return null;
        const video = [...document.querySelectorAll("video")].find(v =>
            handles.get(v)?.id === id && handles.get(v).src === v.currentSrc && !v.mediaKeys && !v.webkitKeys);
        if (!video) return null;
        following = {owner, video, src:video.currentSrc, muted:video.muted, rate:video.playbackRate, paused:video.paused, time:video.currentTime};
        try {
            video.muted = true;
            const rate = accelerate(video);
            video.play().catch(() => restore(owner));
            return {rate};
        } catch (_) { restore(owner); return null; }
    }
    let serial = 0, active;
    if (!window.MediaSource || !window.SourceBuffer) {
        Object.defineProperty(window, "__ytdPlayback", { value: (action, id, owner, position) => action === "list" ? [] : follow(action, id, owner, position) });
        return;
    }
    // Same append ordering and seek recovery as the main app's player-buffers.cjs.
    const limit = 96 * 1024 * 1024;
    const sources = new Map();
    const tracks = new WeakMap();
    let queued = 0;

    function discard(state) {
        state.lost = true;
        for (const track of state.tracks) {
            for (const item of track.items) queued -= item.data.byteLength;
            clearLater(track);
            track.items.length = 0;
        }
    }

    // A resumed player can retain its original buffered island after a seek
    // to zero. Keep those fragments separate until the prefix reaches them.
    function clearLater(track) {
        for (const item of track.later) queued -= item.data.byteLength;
        track.later.length = 0;
    }

    function updateTrack(track, ranges) {
        const item = track.items.at(-1);
        const gap = 0.05; // Allow timestamp rounding between adjacent fragments.
        if (!ranges.length) {
            clearLater(track);
            item.end = 0;
            item.ready = true;
            return;
        }
        const start = ranges.start(0);
        if (track.end && start > track.end + gap) return discard(track.state);
        const end = ranges.end(ranges.length - 1);
        item.ready = true;
        item.end = end;
        if (!track.end && start > 0.5) {
            if (!track.later.length) track.resumeAt = start;
            track.later.push(track.items.pop());
            return;
        }

        // If seeking flushed the old buffer, the player will fetch it again.
        if (track.later.length && end < track.resumeAt - gap) clearLater(track);
        for (let i = 1; i < ranges.length; i++) {
            if (ranges.start(i) - ranges.end(i - 1) <= gap) continue;
            if (!track.later.length || Math.abs(ranges.start(i) - track.resumeAt) > gap) return discard(track.state);
            item.end = track.end = ranges.end(i - 1);
            return;
        }
        if (track.later.length) {
            item.end = track.resumeAt;
            track.items.push(...track.later);
            track.later.length = 0;
        }
        track.end = end;
    }

    const createURL = URL.createObjectURL;
    URL.createObjectURL = function (object) {
        const url = createURL.apply(this, arguments);
        if (object instanceof MediaSource && sources.size < 16) {
            const state = { id: ++serial, tracks: [], source: object };
            sources.set(url, state);
            object.addEventListener?.("sourceclose", () => {
                discard(state);
                sources.delete(url);
            }, { once: true });
            tracks.set(object, state);
        }
        return url;
    };

    const add = MediaSource.prototype.addSourceBuffer;
    MediaSource.prototype.addSourceBuffer = function (mime) {
        const buffer = add.apply(this, arguments);
        const state = tracks.get(this);
        if (!state) return buffer;
        const kind = String(mime).split("/")[0].toLowerCase();
        if (!["video", "audio"].includes(kind)) return buffer;
        if (state.tracks.some(track => track.kind === kind)) {
            discard(state);
            return buffer;
        }
        const track = { kind, items: [], later: [], state };
        state.tracks.push(track);
        tracks.set(buffer, track);
        for (const event of ["abort", "error"]) buffer.addEventListener?.(event, () => discard(state));
        buffer.addEventListener?.("update", () => {
            const item = track.items.at(-1);
            if (!item || item.ready) return;
            try {
                updateTrack(track, buffer.buffered);
            } catch { discard(state); }
        });
        return buffer;
    };

    const append = SourceBuffer.prototype.appendBuffer;
    SourceBuffer.prototype.appendBuffer = function (data) {
        const result = append.apply(this, arguments);
        const track = tracks.get(this);
        if (!track || track.state.lost) return result;
        try {
            const view = ArrayBuffer.isView(data)
                ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : new Uint8Array(data);
            if (queued + view.byteLength > limit || track.items.length + track.later.length >= 4096) discard(track.state);
            else if (view.length) {
                track.items.push({ data: view.slice(), offset: 0 });
                queued += view.byteLength;
            }
        } catch { discard(track.state); }
        return result;
    };

    document.addEventListener("encrypted", e => {
        const state = sources.get(e.target.currentSrc);
        if (state) {
            state.encrypted = true;
            discard(state);
        }
    }, true);

    const stop = p => {
        if (active !== p) return;
        active = undefined;
        p.video.playbackRate = p.rate;
        p.video.muted = p.muted;
        if (p.paused) { p.video.pause(); if (p.rewind) p.video.currentTime = p.time; }
        discard(p);
    };
    window.addEventListener("pagehide", () => { if (active) stop(active); });
    Object.defineProperty(window, "__ytdPlayback", { value(action, id, owner, position) {
        if (["follow", "seen", "restore"].includes(action)) return follow(action, id, owner, position);
        if (action === "list") {
            const list = [];
            for (const video of document.querySelectorAll("video")) {
                const p = sources.get(video.currentSrc);
                if (!p || p.encrypted || !p.tracks.some(t => t.kind === "video") || active || video.mediaKeys || video.webkitKeys ||
                    !Number.isFinite(video.duration) || !video.videoHeight) continue;
                p.video = video;
                list.push([p.id, video.videoWidth, video.videoHeight, Math.ceil(video.duration), !!p.lost]);
            }
            return list;
        }
        const p = Array.from(sources.values()).find(entry => entry.id === id);
        if (!p) return null;
        if (action === "stop") { if (p.owner === owner) stop(p); return true; }
        const v = p.video;
        if (p.lost || !v || v.mediaKeys || v.webkitKeys || sources.get(v.currentSrc) !== p) return null;
        if (action === "start") {
            if (active || following) return null;
            active = p;
            p.owner = owner;
            p.rate = v.playbackRate; p.muted = v.muted; p.paused = v.paused;
            p.time = v.currentTime;
            p.rewind = p.tracks.some(t => t.later.length && !t.end);
            try {
                if (p.rewind) v.currentTime = 0;
                v.muted = true;
                accelerate(v);
                v.play().catch(() => { if (p.owner === owner) stop(p); });
            } catch (_) { stop(p); return null; }
            p.startedWithAudio = p.tracks.some(t => t.kind === "audio");
            return { audio: p.startedWithAudio, rate:v.playbackRate, duration:v.duration };
        }
        if (active !== p || p.owner !== owner) return null;
        if (p.startedWithAudio !== p.tracks.some(t => t.kind === "audio")) return null;
        const next = p.tracks.filter(t => t.items[0]?.ready)
            .sort((a,b) => a.items[0].end - b.items[0].end)[0];
        const item = next?.items[0];
        if (item) {
            const bytes = item.data.subarray(item.offset, item.offset + 256 * 1024);
            let text = "";
            for (let i=0; i<bytes.length; i+=8192)
                text += String.fromCharCode(...bytes.subarray(i, i+8192));
            item.offset += bytes.length;
            if (item.offset === item.data.length) {
                queued -= item.data.length; next.items.shift();
            }
            return { complete:item.offset === item.data.length, end:item.end, kind: next.kind, data: btoa(text) };
        }
        const end = Math.min(...p.tracks.map(track => track.end || 0));
        const drained = p.tracks.every(t => !t.items.length && !t.later.length);
        return { rate:v.playbackRate, duration:v.duration, percent: 100 * end / v.duration,
            done: drained && end >= v.duration - Math.min(0.12, v.duration * 0.02),
            ended: drained && (v.ended || p.source.readyState === "ended") };
    }});
})();
