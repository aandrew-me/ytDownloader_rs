// Keep a bounded per-document list even after the resource timing buffer fills.
// Only readable, bounded manifest text may accompany a scan. No cookies or request headers.
(() => {
    // Keep a bounded, consumable history, including extensionless segments.
    const received = new Set();
    let documentPage = location.href;
    function checkPage() {
        if (documentPage === location.href) return;
        documentPage = location.href;
        manifests.clear();
        received.clear();
        found.clear();
        origins.clear();
    }
    window.addEventListener?.("pageshow", checkPage);
    window.addEventListener?.("popstate", checkPage);
    Object.defineProperty(window, "__ytdSeen", {value: () => {
        checkPage();
        const entries = [];
        for (const key of received) {
            entries.push(key);
            received.delete(key);
            if (entries.length >= 48) break;
        }
        return {entries, more: received.size > 0};
    }});
    const found = new Map(), origins = new Map(), manifests = new Map();
    const isManifest = (url, mime) => /\.(m3u8|mpd)([?#]|$)/i.test(url) || /mpegurl|dash\+xml/i.test(mime);
    function save(url, text, page) {
        if (page !== location.href || !found.has(url) || typeof text !== "string" ||
            text.length > 32768 || !/^(?:#EXTM3U|<)/.test(text.trimStart())) return;
        if (manifests.size >= 8) manifests.delete(manifests.keys().next().value);
        manifests.set(url, text);
    }
    let pending = 0;
    async function copy(response, page) {
        if (pending >= 3 || !response.body || Number(response.headers.get("content-length")) > 32768) return;
        const reader = response.clone().body.getReader();
        pending++;
        try {
            const decoder = new TextDecoder();
            let text = "", bytes = 0;
            while (true) {
                const {value, done} = await reader.read();
                if (done) return save(response.url, text + decoder.decode(), page);
                bytes += value.byteLength;
                if (bytes > 32768 || page !== location.href) { reader.cancel().catch(() => {}); return; }
                text += decoder.decode(value, {stream:true});
            }
        } finally { pending--; }
    }
    Object.defineProperty(window, "__ytdManifests", { value: () => {
        checkPage();
        return Array.from(manifests).reverse();
    }});
    Object.defineProperty(window, "__ytdOrigins", { value: () => Array.from(origins).filter(([,page]) => page === location.href).map(([host]) => host) });
    const remember = (url, type = "", range = "") => {
        checkPage();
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
        const previous = found.get(url);
        found.delete(url);
        found.set(url, {page, mime: mime || previous?.mime || ""});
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
        const started = location.href;
        const result = fetch.apply(this, args);
        result.then(response => {
            if (started === location.href && response.ok) {
                const range = response.status === 206 ? new Headers(args[1]?.headers || args[0]?.headers).get("range") : "";
                const mime = response.headers.get("content-type");
                remember(response.url, mime, range);
                if (response.status === 200 && isManifest(response.url, mime)) copy(response, started).catch(() => {});
            }
        }).catch(() => {});
        return result;
    };
    const send = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.send = function (...args) {
        const started = location.href;
        this.addEventListener("loadend", () => {
            if (started === location.href && this.status >= 200 && this.status < 300)
                remember(this.responseURL, this.getResponseHeader("content-type"),
                    this.status === 206 ? this.getResponseHeader("content-range")?.split("/")[0].replace("bytes ", "bytes=") : "");
            if (started === location.href && this.status === 200 && ["", "text"].includes(this.responseType)
                && isManifest(this.responseURL, this.getResponseHeader("content-type")))
                save(this.responseURL, this.responseText, started);
        }, { once: true });
        return send.apply(this, args);
    };
})();
