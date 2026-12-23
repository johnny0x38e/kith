// Kith static PWA Service Worker (handwritten, zero build toolchain).
// Caches only the static app shell; strictly bypasses API, SSE, and auth flows.
const CACHE_NAME = "kith-shell-v2";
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

// The page reports the asset version it computed; drop older `?v=` copies of `/pkg/*` so a new
// build does not leave stale entries behind (K-260).
self.addEventListener("message", (event) => {
    const data = event.data;
    if (!data || data.type !== "kith-shell-version" || typeof data.version !== "string") {
        return;
    }
    event.waitUntil(
        caches.open(CACHE_NAME).then(async (cache) => {
            const requests = await cache.keys();
            const stale = requests.filter((request) => {
                const url = new URL(request.url);
                if (!url.pathname.startsWith("/pkg/")) {
                    return false;
                }
                return url.searchParams.get("v") !== data.version;
            });
            await Promise.all(stale.map((request) => cache.delete(request)));
        }),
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

function putInCache(request, response) {
    if (response && response.ok && response.type === "basic") {
        const copy = response.clone();
        caches
            .open(CACHE_NAME)
            .then((cache) => cache.put(request, copy))
            .catch(() => undefined);
    }
}

// Versioned `/pkg/*` files are immutable, so a cached copy is always current for that build:
// serve it first and only hit the network on a cache miss (K-260).
function cacheFirst(request) {
    return caches.match(request).then((cached) => {
        if (cached) {
            return cached;
        }
        return fetch(request).then((response) => {
            putInCache(request, response);
            return response;
        });
    });
}

function networkFirst(request) {
    return fetch(request)
        .then((response) => {
            putInCache(request, response);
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
        });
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

    event.respondWith(url.pathname.startsWith("/pkg/") ? cacheFirst(request) : networkFirst(request));
});
