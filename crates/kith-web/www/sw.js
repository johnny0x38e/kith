// Kith static PWA Service Worker (handwritten, zero build toolchain).
// Caches only the static app shell; strictly bypasses API, SSE, and auth flows.
const CACHE_NAME = "kith-shell-v1";
const SHELL_URLS = [
    "/",
    "/manifest.webmanifest",
    "/assets/flying.svg",
    "/assets/icon-192.png",
    "/assets/icon-512.png",
    "/assets/icon-maskable-512.png",
    "/assets/apple-touch-icon.png",
];

self.addEventListener("install", (event) => {
    event.waitUntil(
        caches
            .open(CACHE_NAME)
            .then((cache) =>
                Promise.all(
                    SHELL_URLS.map((url) => cache.add(new Request(url, { cache: "reload" })).catch(() => undefined)),
                ),
            )
            .then(() => self.skipWaiting()),
    );
});

self.addEventListener("activate", (event) => {
    event.waitUntil(
        caches
            .keys()
            .then((keys) =>
                Promise.all(
                    keys
                        .filter((key) => key.startsWith("kith-shell-") && key !== CACHE_NAME)
                        .map((key) => caches.delete(key)),
                ),
            )
            .then(() => self.clients.claim()),
    );
});

function isShellPath(url) {
    const path = url.pathname;
    return (
        path === "/" ||
        path === "/index.html" ||
        path === "/manifest.webmanifest" ||
        path.startsWith("/pkg/") ||
        path.startsWith("/assets/")
    );
}

self.addEventListener("fetch", (event) => {
    const { request } = event;
    if (request.method !== "GET") {
        return;
    }

    const url = new URL(request.url);
    if (url.origin !== self.location.origin) {
        return;
    }

    // Never intercept API calls, SSE streams, auth endpoints, or one-time login links.
    const accept = request.headers.get("Accept") || "";
    if (
        url.pathname.startsWith("/v1/") ||
        accept.includes("text/event-stream") ||
        url.searchParams.has("quick-login")
    ) {
        return;
    }

    if (!isShellPath(url)) {
        return;
    }

    event.respondWith(
        fetch(request)
            .then((response) => {
                if (response && response.ok && response.type === "basic") {
                    const copy = response.clone();
                    caches
                        .open(CACHE_NAME)
                        .then((cache) => cache.put(request, copy))
                        .catch(() => undefined);
                }
                return response;
            })
            .catch(async () => {
                const cached = await caches.match(request);
                if (cached) {
                    return cached;
                }
                if (request.mode === "navigate") {
                    const root = await caches.match("/");
                    if (root) {
                        return root;
                    }
                }
                throw new Error("Offline and no cached shell asset available");
            }),
    );
});
