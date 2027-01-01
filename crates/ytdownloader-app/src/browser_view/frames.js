// Commands contain only numeric handles. Signed URLs and captured bytes go
// directly to the host, never through an embedding site's message listener.
(() => {
    const random = () => crypto.getRandomValues(new Uint32Array(1))[0] || 1;
    const frame = window === top ? 0 : random();
    const send = window.ipc?.postMessage?.bind(window.ipc) || window.chrome?.webview?.postMessage?.bind(window.chrome.webview)
        || window.webkit?.messageHandlers?.ipc?.postMessage?.bind(window.webkit.messageHandlers.ipc);
    const relay = msg => {
        for (let i=0; i<Math.min(window.frames.length, 24); i++) {
            try { window.frames[i].postMessage(msg, "*"); } catch (_) {}
        }
    };
    if (!frame) {
        let page, token;
        Object.defineProperty(window, "__ytdScan", { value() {
            if (page !== location.href) { page = location.href; token = random(); }
            relay({ ytdScan: token });
            return token;
        }});
        Object.defineProperty(window, "__ytdRoute", { value: relay });
        return;
    }
    if (!send) return;
    addEventListener("message", event => {
        if (event.source !== parent || !event.data) return;
        const msg = event.data;
        if (Number.isInteger(msg.ytdScan)) {
            relay({ ytdScan: msg.ytdScan });
            const snapshot = __SNAPSHOT__;
            if (snapshot && (snapshot.sources.length || snapshot.players.length))
                send(JSON.stringify({frame, token:msg.ytdScan, snapshot}));
        } else if (Number.isInteger(msg.ytdFrame) && Number.isInteger(msg.seq)
            && Number.isInteger(msg.id) && ["start","take","stop","follow","seen","restore"].includes(msg.action)) {
            if (msg.ytdFrame !== frame) return relay(msg);
            const result = window.__ytdPlayback?.(msg.action, msg.id, msg.owner, msg.position);
            send(JSON.stringify({frame, seq:msg.seq, result:result ?? null}));
        }
    });
})();
