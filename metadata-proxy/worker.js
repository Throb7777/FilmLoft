const TMDB_BASE = "https://api.themoviedb.org/3";
const BANGUMI_BASE = "https://api.bgm.tv/v0";
const JSON_HEADERS = { "Content-Type": "application/json; charset=utf-8" };

export default {
  async fetch(request, env) {
    try {
      if (request.method === "OPTIONS") return withCors(new Response(null, { status: 204 }), env);
      const url = new URL(request.url);
      const segments = url.pathname.split("/").filter(Boolean);
      if (!segments.length) return withCors(json({ ok: true, service: "FilmLoft metadata proxy" }), env);

      if (segments[0] === "tmdb") return withCors(await handleTmdb(request, url, segments, env), env);
      if (segments[0] === "bangumi") return withCors(await handleBangumi(request, url, segments, env), env);
      return withCors(json({ error: "not_found" }, 404), env);
    } catch (error) {
      return withCors(json({ error: "proxy_error", message: String(error?.message ?? error) }, 500), env);
    }
  },
};

async function handleTmdb(request, url, segments, env) {
  if (request.method !== "GET") return json({ error: "method_not_allowed" }, 405);
  if (!env.TMDB_API_KEY) return json({ error: "tmdb_key_missing" }, 503);

  let upstreamPath = null;
  if (segments.length === 3 && segments[1] === "search" && ["movie", "tv"].includes(segments[2])) {
    upstreamPath = `/search/${segments[2]}`;
  } else if (segments.length === 3 && ["movie", "tv"].includes(segments[1])) {
    upstreamPath = `/${segments[1]}/${encodeURIComponent(segments[2])}`;
  } else if (segments.length === 5 && segments[1] === "tv" && segments[3] === "season") {
    upstreamPath = `/tv/${encodeURIComponent(segments[2])}/season/${encodeURIComponent(segments[4])}`;
  }
  if (!upstreamPath) return json({ error: "tmdb_route_not_found" }, 404);

  const upstream = new URL(TMDB_BASE + upstreamPath);
  for (const [key, value] of url.searchParams.entries()) upstream.searchParams.set(key, value);
  upstream.searchParams.set("api_key", env.TMDB_API_KEY);
  return fetchJson(upstream.toString(), { method: "GET" });
}

async function handleBangumi(request, url, segments, env) {
  const headers = {
    "User-Agent": env.BANGUMI_USER_AGENT || "FilmLoft/0.1 metadata proxy",
    "Content-Type": "application/json",
  };
  if (env.BANGUMI_TOKEN) headers.Authorization = `Bearer ${env.BANGUMI_TOKEN}`;

  if (request.method === "POST" && segments.length === 3 && segments[1] === "search" && segments[2] === "subjects") {
    return fetchJson(`${BANGUMI_BASE}/search/subjects`, {
      method: "POST",
      headers,
      body: await request.text(),
    });
  }
  if (request.method === "GET" && segments.length === 3 && segments[1] === "subjects") {
    const upstream = new URL(`${BANGUMI_BASE}/subjects/${encodeURIComponent(segments[2])}`);
    for (const [key, value] of url.searchParams.entries()) upstream.searchParams.set(key, value);
    return fetchJson(upstream.toString(), { method: "GET", headers });
  }
  return json({ error: "bangumi_route_not_found" }, 404);
}

async function fetchJson(url, init) {
  const response = await fetch(url, init);
  const body = await response.text();
  return new Response(body, {
    status: response.status,
    headers: {
      ...JSON_HEADERS,
      "Cache-Control": response.ok ? "public, max-age=86400" : "no-store",
    },
  });
}

function json(payload, status = 200) {
  return new Response(JSON.stringify(payload), { status, headers: JSON_HEADERS });
}

function withCors(response, env) {
  const headers = new Headers(response.headers);
  headers.set("Access-Control-Allow-Origin", env.ALLOWED_ORIGIN || "*");
  headers.set("Access-Control-Allow-Methods", "GET,POST,OPTIONS");
  headers.set("Access-Control-Allow-Headers", "Content-Type,Authorization");
  return new Response(response.body, { status: response.status, statusText: response.statusText, headers });
}
