// Keep a bounded per-document list even after the resource timing buffer fills.
// No IPC, response bodies, cookies or request headers are exposed.
(() => {
    // Keep a bounded, consumable history, including extensionless segments.
    const received = new Set();
    Object.defineProperty(window, "__ytdSeen", {value: () => {
        const entries = [];
        for (const key of received) {
            entries.push(key);
            received.delete(key);
            if (entries.length >= 48) break;
        }
        return {entries, more: received.size > 0};
    }});
    const found = new Map(), origins = new Map();
    Object.defineProperty(window, "__ytdOrigins", { value: () => Array.from(origins).filter(([,page]) => page === location.href).map(([host]) => host) });
    const remember = (url, type = "", range = "") => {
        if (!url || url.length > 4096 || !/^https?:\/\//i.test(url)) return;
        const path = url.split(/[?#]/, 1)[0];
        if (/\.(?:m4s|ts|cmfv|cmfa|aac|m4a|mp4|m3u8|mpd)$/i.test(path)
            || /^(audio|video)\/|octet-stream|mpegurl/i.test(type)) {
            if (received.size >= 4096) received.delete(received.values().next().value);
            received.add(url + (range && /^bytes=\d+-\d+$/.test(range) ? " " + range : ""));
        }
        if (origins.size < 64 && (/\.(?:m4s|ts|cmfv|cmfa|aac|m4a|mp4|m3u8|mpd)$/i.test(path) || /^(audio|video)\//i.test(type)))
            origins.set(new URL(url).origin, location.href);
        if (/\.(?:m4s|ts|cmfv|cmfa|aac|m4a)$/i.test(path) ||
            /\/(?:init|chunk|segment|frag)[-_.\d]/i.test(path)) return;
        const mime = (type || "").split(";")[0].trim().toLowerCase();
        if (!/\.(?:m3u8|mpd|mp4|webm|mov|mkv|avi|m4v)$/i.test(path) &&
            !/^(?:(?:application|audio)\/(?:x-|vnd\.apple\.)?mpegurl|application\/dash\+xml|video\/(?:mp4|webm|quicktime|x-matroska|x-msvideo))$/.test(mime)) return;
        const page = location.href;
        if (page.length > 4096 || mime.length > 80) return;
        if (!found.has(url) && found.size >= 80) found.delete(found.keys().next().value);
        if (mime || !found.has(url)) found.set(url, { page, mime });
    };
    Object.defineProperty(window, "__ytdMedia", { value: () =>
        Array.from(found).filter(([, item]) => item.page === location.href)
            .map(([url, item]) => [url, item.mime])
    });
    if (window.PerformanceObserver) {
        const observer = new PerformanceObserver(list => {
            for (const entry of list.getEntries()) remember(entry.name, entry.contentType);
        });
        observer.observe({ entryTypes: ["resource"] });
    }
    // Content-Type identifies extensionless manifests on fetch and XHR players.
    const fetch = window.fetch;
    if (fetch) window.fetch = function (...args) {
        const result = fetch.apply(this, args);
        result.then(response => {
            if (response.ok) {
                const range = response.status === 206 ? new Headers(args[1]?.headers || args[0]?.headers).get("range") : "";
                remember(response.url, response.headers.get("content-type"), range);
            }
        }).catch(() => {});
        return result;
    };
    const send = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.send = function (...args) {
        this.addEventListener("loadend", () => {
            if (this.status >= 200 && this.status < 300)
                remember(this.responseURL, this.getResponseHeader("content-type"),
                    this.status === 206 ? this.getResponseHeader("content-range")?.split("/")[0].replace("bytes ", "bytes=") : "");
        }, { once: true });
        return send.apply(this, args);
    };
})();
