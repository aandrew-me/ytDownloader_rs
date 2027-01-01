(() => {
    const page = location.href;
    if (page.length > 4096) return null;
    const sources = [], details = [], types = [];
    const seen = new Map();
    const add = (raw, base, type, player) => {
        if (!raw || raw.length > 4096 || sources.length >= 24) return;
        try {
            const u = new URL(raw, base);
            if (!/^https?:$/.test(u.protocol) || u.username || u.password ||
                u.hash || u.href.length > 4096) return;
            const mime = (type || "").split(";")[0].trim().toLowerCase().slice(0, 80);
            if (seen.has(u.href)) {
                const index = seen.get(u.href);
                if (!types[index]) types[index] = mime;
                return;
            }
            seen.set(u.href, sources.length);
            sources.push(u.href);
            types.push(mime);
            details.push(player ? [
                Math.trunc(player.videoWidth || 0), Math.trunc(player.videoHeight || 0),
                Number.isFinite(player.duration) ? Math.trunc(player.duration) : 0,
                window.__ytdHandle?.(player) || 0, (player.poster || "").slice(0, 2048)
            ] : null);
        } catch (_) {}
    };
    const docs = [document], players = [], origins = new Set();
    for (const doc of docs) {
        const frames = window.__ytdScan || (window.top && window !== window.top) ? [] : doc.getElementsByTagName("iframe");
        for (let i = 0; i < Math.min(frames.length, 20) && docs.length < 20; i++) {
            if (frames[i].contentDocument) docs.push(frames[i].contentDocument);
        }
        let encrypted = false;
        for (const tag of ["video", "audio"]) {
            const players = doc.getElementsByTagName(tag);
            for (let i = 0; i < Math.min(players.length, 32); i++) {
                const player = players[i];
                if (player.mediaKeys || player.webkitKeys) { encrypted = true; continue; }
                if (player.srcObject) continue;
                add(player.currentSrc, doc.baseURI, "", player);
                add(player.getAttribute("src"), doc.baseURI);
                for (let j = 0; j < Math.min(player.children.length, 32); j++) {
                    const child = player.children[j];
                    if (child.localName === "source") add(child.getAttribute("src"), doc.baseURI, child.type);
                }
            }
        }
        if (encrypted) continue;
        try {
            for (const tuple of doc.defaultView.__ytdPlayback?.("list") || [])
                players.push([docs.indexOf(doc), ...tuple]);
            for (const origin of doc.defaultView.__ytdOrigins?.() || []) {
                if (origins.size < 64) origins.add(origin);
            }
            const entries = doc.defaultView.__ytdMedia().slice(0, 80);
            // Keep master playlists ahead of individual renditions and files.
            for (const manifest of [true, false]) {
                for (const [url, mime] of entries) {
                    if (manifest === (/\.(m3u8|mpd)([?#]|$)/i.test(url) || /mpegurl|dash\+xml/i.test(mime)))
                        add(url, doc.baseURI, mime);
                }
            }
        } catch (_) {}
    }
    const manifests = [];
    let budget = 48000;
    for (const [url,text] of window.__ytdManifests?.() || []) {
        if (!seen.has(url)) continue;
        const size = JSON.stringify([url,text]).length;
        if (size > budget) continue;
        budget -= size;
        manifests.push([url,text]);
    }
    return { manifests, token: window.__ytdScan?.(), page, sources, details, types, players: players.slice(0, 8), origins: [...origins],
        title: (document.title || "").slice(0, 160), agent: (window.navigator?.userAgent || "").slice(0,512) };
})()
