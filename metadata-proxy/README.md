# FilmLoft Metadata Proxy

This Cloudflare Worker keeps TMDB and Bangumi credentials out of the open-source desktop client.

## Deploy

1. Copy `wrangler.toml.example` to `wrangler.toml`.
2. Run `wrangler secret put TMDB_API_KEY`.
3. Optional: run `wrangler secret put BANGUMI_TOKEN`.
4. Run `wrangler deploy`.
5. Build the desktop app with `LOCAL_CINEMA_METADATA_PROXY_URL=https://your-worker.workers.dev`.

The desktop app still accepts user-provided keys in settings. A configured proxy is tried first.
