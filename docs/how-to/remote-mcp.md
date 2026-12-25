# How to run CodeSculpt as a remote MCP server

`codesculpt-mcp --http` serves CodeSculpt's MCP tools from one URL, so people can use it from
claude.ai, ChatGPT, Cursor, Claude Code or VS Code with nothing installed. It is the native
server (multi-core, about 5 MB), speaking the MCP **Streamable HTTP** transport, with the same
tools as the stdio server: `eval`, `inspect`, `tx`, `export`, plus `upload` for sending files.

Run it in a container on a platform that terminates HTTPS for you (Fly.io, Render, Railway,
Cloudflare Containers, any VM behind a proxy). A Cloudflare **Worker** on its own is not enough:
the free plan allows 10 ms of CPU per request, and a single boolean can take longer.

You deploy it; nothing here creates accounts or deploys for you.

## Run it locally

```sh
cargo build --release -p codesculpt-mcp
./target/release/codesculpt-mcp --http 127.0.0.1:8787
```

It prints one line with the endpoint (`http://127.0.0.1:8787/mcp`) and then one JSON access-log
line per request on stderr. `--http :PORT` (or `--http 0.0.0.0`) listens on all interfaces;
`--http` alone uses `127.0.0.1` and `$PORT` (else 8787). `codesculpt-mcp --http --help` lists
every option.

Try it with `curl`:

```sh
curl -sS -D - http://127.0.0.1:8787/mcp \
  -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"curl","version":"1"}}}'
# copy the Mcp-Session-Id header from the answer, then:
curl -sS http://127.0.0.1:8787/mcp -H 'Content-Type: application/json' \
  -H 'Mcp-Session-Id: <id>' \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"eval","arguments":{"code":"units(\"mm\")\nb = box(20, 10, 4)","out":["b.stl","b.bambu.3mf"]}}}'
```

Connect Claude Code to the local server with
`claude mcp add --transport http codesculpt http://127.0.0.1:8787/mcp`, or open the MCP
Inspector (`npx @modelcontextprotocol/inspector`), pick "Streamable HTTP" and enter the URL.

## What the server does

| Request | Answer |
| --- | --- |
| `POST /mcp` with `initialize` | A new session: `Mcp-Session-Id` header, negotiated `protocolVersion` (2025-11-25, 2025-06-18, 2025-03-26 or 2024-11-05; an unknown version gets the newest) and short `instructions` for the agent. |
| `POST /mcp` with a request | JSON (`application/json`). A client whose `Accept` lists only `text/event-stream` gets the answer as one SSE `message` event. Batches (2025-03-26 clients) get an array. |
| `POST /mcp` with only notifications or responses | `202 Accepted`, no body. |
| `POST /mcp` without `Mcp-Session-Id` (not `initialize`) | `400`. |
| `POST /mcp` with an ended session | `404` and a JSON-RPC error that says why: expired after the idle time, evicted (server full), ended by `DELETE`, or unknown. Clients then start a new session. |
| `MCP-Protocol-Version` header the server does not speak | `400`. |
| `GET /mcp` | `405`: the server never sends requests of its own, so it opens no SSE stream. |
| `DELETE /mcp` with `Mcp-Session-Id` | `204`: the session, its scene, its uploads and its download links are gone. |
| `OPTIONS` | CORS preflight (see [Browsers and origins](#browsers-and-origins)). |
| `GET /dl/<id>/<name>` | A file an export made: `Content-Disposition: attachment`, `Cache-Control: no-store`. `404` once the link has expired. |
| `PUT /upload/<id>` | The bytes of a file announced with the `upload` tool (one use). |
| `GET /health` | `{"status":"ok","version":...,"sessions":N,"calls":N,"download_bytes":N,"uptime_s":N}` for health checks. |

### Tools

`eval`, `inspect`, `tx` and `export` are the stdio server's tools, with the same descriptions and
the same handlers, so answers read the same. In a remote session:

- **Paths are file names.** `out`, `path` and `paths` keep only the last path component
  (`/tmp/x/plate.bambu.3mf` becomes `plate.bambu.3mf`); nothing is written to the server's disk.
- **PNG previews come back inline** as image content, as on stdio.
- **Every other file comes back as a download link** in the text
  (`file 'plate.bambu.3mf': https://host/dl/<id>/plate.bambu.3mf (4.8 KB, link valid 15 min)`).
  Files up to `--inline-max` (16 KB) are also embedded as an MCP resource
  (`{"type":"resource","resource":{"uri":<link>,"mimeType":"model/stl","blob":<base64>}}`).
- **`load()`, `outline()`, `heightmap()` and fonts read only uploaded files** and the two
  built-in examples `flower.png` and `mandala.svg`. Reading a server path fails with
  "filesystem import disabled ... send it with the upload tool".
- **`upload`** takes `name` and either `data` (base64, for small files) or no data, in which case
  it answers with a one-time URL valid 10 minutes for an HTTP `PUT` of the raw bytes
  (`curl -sS -T part.stl '<url>'`), which costs an agent with a shell far fewer tokens than base64.
  Uploads stay for the whole session, also across `tx reset` and a stopped call.
- `.blend` export is refused (it needs Blender on the server); export `.glb` instead.
- **Clips** (`out: ["clip.gif"]` or `.y4m` after `animate()`; `export` of a `.gif` turns the scene)
  are encoded in memory and come back as one link, like any file. Every frame keeps the
  `--max-faces` limit and the whole clip the `--call-timeout`. Numbered `.png` frames and the
  path-traced `.studio.gif` / `.studio.y4m` are refused; use the CLI for those.
- **Customizer pages:** `eval` with an `.html` in `out` of a script with `param()`s returns a page
  with a slider or field per param that runs the script again in the browser. The Docker image
  below builds the server with `--features customizer`; a server you build yourself needs
  `cargo build --release -p codesculpt-mcp --features customizer`, else it returns the plain viewer
  and a `NOTE:`.
- The tools carry MCP annotations (`inspect` is read-only, none of them reach outside the server).

## Options and defaults

Every option is also an environment variable `CODESCULPT_MCP_<NAME>` (for example
`CODESCULPT_MCP_TOKEN`, `CODESCULPT_MCP_MAX_SESSIONS`); a flag wins over its variable. Sizes
take `k`/`M`/`G`, times take `ms`/`s`/`m`/`h`. Unknown options stop the server, so a typo in
`--token` cannot start an open server; `--root` and `--log` are refused too (they are stdio
options).

| Option | Default | Meaning |
| --- | --- | --- |
| `--http [HOST[:PORT]]` | `127.0.0.1`, `$PORT` or 8787 | Listen address (`CODESCULPT_MCP_HTTP`). |
| `--token T` | none | Bearer token, 16+ characters; repeat (or comma-separate) to rotate. |
| `--public-url URL` | from `X-Forwarded-Proto` + `Host` | Base of download and upload links, e.g. `https://codesculpt.example.com`. Set it in production. |
| `--allow-origin O` | claude.ai, chatgpt.com, chat.openai.com | Browser origins allowed (repeatable, `*` = any). Loopback origins are always allowed. |
| `--max-sessions N` | 64 | Sessions in memory; a full server evicts the least recently used idle one. |
| `--session-ttl` | 30m | A session idle this long expires. |
| `--call-timeout` | 30s | Wall time of one tool call. |
| `--max-calls N` | CPU count (2 to 64) | Tool calls running at once, server-wide. |
| `--max-conns N` | 256 | Open connections. |
| `--max-body` | 16M | Request body. |
| `--max-upload` | 8M | One uploaded file (a session holds 16 files, twice this in total). |
| `--max-export` | 64M | One exported file. |
| `--inline-max` | 16K | Exports up to this size are also embedded in the answer (0 = links only). |
| `--download-ttl` | 15m | Lifetime of a download link. |
| `--download-store` | 256M | All download files together (oldest go first). |
| `--max-faces N` | 500000 | Faces of all parts and instances in one session. |
| `--rate N` | 600 | Requests per minute per client IP, bursts of N/2 (0 = off). |
| `--ip-header NAME` | none | Header with the client IP behind a proxy: `fly-client-ip`, `cf-connecting-ip`, or `x-forwarded-for` (its last entry). |
| `--max-rss-mb N` | 90% of the container limit | Memory guard (0 = off). |
| `--deny-ip IP` | none | Refuse a client (repeatable). |
| `--terse` | off (on in `Dockerfile.mcp`) | One short line per healthy part, fewer tokens per answer (`CODESCULPT_TERSE=1`). |

## Limits, and what a client sees

| Limit | What happens |
| --- | --- |
| Body over `--max-body` | `413` (with `Expect: 100-continue` before the body is sent). |
| A call over `--call-timeout` | The tool answers `isError` with "ran longer than this server's 30 s limit and was stopped". The call runs on its own thread; the session goes on at once with a fresh scene (its uploads kept) and the late result is thrown away. A thread cannot be killed, so the cut-off call keeps a `--max-calls` slot until it really ends. |
| A session over `--max-faces` | That `eval` is undone and answers `isError`. Each part also keeps the core limit of 200,000 faces, and scripts the statement and loop limits of the language. |
| `--max-calls` calls already running | `isError` "the server is busy", retry in a few seconds. |
| Session idle past `--session-ttl` | `404` with "Session expired ...". |
| `--max-sessions` reached | The least recently used idle session is evicted (its next request gets `404` "evicted"); if every session is busy, `initialize` gets `503`. |
| Over `--rate` | `429` with `Retry-After`. `/health` is not limited. |
| Memory at 80% of the limit | Sessions idle for a minute are dropped, oldest first. At the limit the process exits (code 70) so the platform restarts it, instead of the kernel killing it later. |

Plan memory at about 300 bytes per face: a session at the 500,000-face limit holds about 150 MB.
Most sessions hold a few thousand faces. 1 GB of RAM serves dozens of ordinary sessions.

## Security and privacy

- **Authentication.** Without `--token` anyone who can reach the server can use it (and its
  CPU); the server warns at start. With tokens, `/mcp` needs `Authorization: Bearer <token>`,
  or the token as the last path segment (`https://host/mcp/<token>`) for clients that cannot send
  headers (claude.ai and ChatGPT connectors take a URL, or OAuth, which this server does not
  implement). A URL with a token in it is a secret: share it like a password, and rotate by
  starting with two tokens, moving clients, then dropping the old one. Download and upload links
  need no token: their 128-bit random ids are the permission, and they expire.
- **No disk.** Sessions live in memory only. Scripts, scenes, uploads and exports are never
  written to disk and are gone when the session ends, expires or the process restarts. Download
  links can be opened by anyone who has the link until it expires (15 minutes by default) or the
  session is deleted.
- **Logs.** One JSON line per request on stderr: time, client IP, method, path (tokens and link
  ids replaced by `***`), status, milliseconds, bytes in and out, JSON-RPC method, tool name,
  whether the tool reported an error, the first 8 characters of the session id, and why a request
  was refused (`auth`, `origin`, `rate`, `session`, `capacity`). Never request bodies, scripts,
  tool arguments, file contents, tokens or full session ids. The client IP is personal data in
  some places: say so in your privacy notice, or keep the logs short.
- **Browsers and origins.** Requests with an `Origin` header that is not allowed get `403`
  (the MCP guard against DNS rebinding). Allowed origins get CORS headers, including
  `Access-Control-Expose-Headers: Mcp-Session-Id` so browser clients can read the session id.
  Server-side connectors send no `Origin` and are not affected.
- **Stopping abuse.** Set `--token`; lower `--rate`, `--max-calls`, `--max-sessions`;
  `--deny-ip`; or scale the service to zero. Behind a proxy, set `--ip-header` so the rate limit
  sees real client IPs. Hosted chat apps call the server from their own IP ranges, so all their
  users share one rate bucket per IP: raise `--rate` (or use `0` with a token) for a busy public
  server.
- TLS comes from the platform's proxy; the server itself speaks plain HTTP/1.1.

## Docker image

[`Dockerfile.mcp`](../../Dockerfile.mcp) builds a static `codesculpt-mcp` (with customizer pages)
into an empty (`scratch`) image that runs as user 65532, needs no writable path and listens on `$PORT` or 8787:

```sh
docker build -f Dockerfile.mcp -t codesculpt-mcp .
docker run --rm -p 8787:8787 --read-only --cap-drop ALL --security-opt no-new-privileges \
  --memory 1g -e CODESCULPT_MCP_TOKEN="$(openssl rand -hex 32)" codesculpt-mcp
```

(The original [`Dockerfile`](../../Dockerfile) still builds the plain HTTP API, `codesculpt-server`.)

Sessions live in one process's memory, so run **one instance** (or route each client to the same
instance). A restart or scale-to-zero ends every session; clients get `404` and start a new one.

## Deploy

The commands below are for you to run with your own accounts. Generate a token first:
`openssl rand -hex 32`. Platform menus change; check each platform's current docs.

### Fly.io

```sh
fly launch --no-deploy --name <app> --dockerfile Dockerfile.mcp --internal-port 8787
fly secrets set CODESCULPT_MCP_TOKEN=<token>
fly deploy --ha=false
```

In `fly.toml`:

```toml
[env]
  CODESCULPT_MCP_PUBLIC_URL = "https://<app>.fly.dev"
  CODESCULPT_MCP_IP_HEADER = "fly-client-ip"

[http_service]
  internal_port = 8787
  force_https = true
  auto_stop_machines = "stop"
  auto_start_machines = true
  min_machines_running = 0

  [[http_service.checks]]
    method = "GET"
    path = "/health"
    interval = "30s"
    timeout = "5s"

[[vm]]
  memory = "1gb"
```

`--ha=false` keeps one machine. Stopped machines lose their sessions; `min_machines_running = 1`
keeps one awake.

### Render

New, Web Service, from your fork of the repository, runtime **Docker**, Dockerfile path
`./Dockerfile.mcp`, health check path `/health`. Environment: `CODESCULPT_MCP_TOKEN` (secret),
`CODESCULPT_MCP_PUBLIC_URL=https://<service>.onrender.com`,
`CODESCULPT_MCP_IP_HEADER=x-forwarded-for`. Render sets `PORT`, which the image uses. Free
instances sleep when idle, which ends sessions.

### Railway

New project from your fork; set the variable `RAILWAY_DOCKERFILE_PATH=Dockerfile.mcp`, plus
`CODESCULPT_MCP_TOKEN`, `CODESCULPT_MCP_PUBLIC_URL=https://<app>.up.railway.app` and
`CODESCULPT_MCP_IP_HEADER=x-forwarded-for`; generate a public domain under Networking and set
the health check path to `/health`. Railway sets `PORT`. Keep one replica.

### Cloudflare Containers

A small Worker forwards every request to one container instance built from `Dockerfile.mcp`
(the Worker only proxies, so its CPU limit does not matter). With the `@cloudflare/containers`
package set up as in Cloudflare's Containers guide, `wrangler.jsonc` holds:

```jsonc
{
  "name": "codesculpt-mcp",
  "main": "src/index.js",
  "compatibility_date": "2025-06-20",
  "containers": [{ "class_name": "CodeSculpt", "image": "./Dockerfile.mcp", "max_instances": 1 }],
  "durable_objects": { "bindings": [{ "name": "CODESCULPT", "class_name": "CodeSculpt" }] },
  "migrations": [{ "tag": "v1", "new_sqlite_classes": ["CodeSculpt"] }]
}
```

and `src/index.js`:

```js
import { Container, getContainer } from "@cloudflare/containers";

export class CodeSculpt extends Container {
  defaultPort = 8787;
  sleepAfter = "30m";
  // envVars: CODESCULPT_MCP_TOKEN (from a Worker secret), CODESCULPT_MCP_PUBLIC_URL,
  // CODESCULPT_MCP_IP_HEADER = "cf-connecting-ip"
}

export default {
  fetch(request, env) {
    return getContainer(env.CODESCULPT).fetch(request); // one named instance: sessions stay together
  },
};
```

Then `wrangler secret put CODESCULPT_MCP_TOKEN` and `wrangler deploy` (the Dockerfile path is
relative to the config file, and the build context is the folder of the Dockerfile, so keep the
config at the repository root or point `image` at a pushed image). Pick an instance type with at
least 1 GiB of memory.

## Add the server to a client

Use your URL in place of `https://host`. With a token, either send the header or use the
`https://host/mcp/<token>` form.

- **claude.ai and Claude Desktop:** Settings, Connectors, "Add custom connector": a name and
  the URL. Custom connectors take OAuth or no authentication, so for a private server enter
  `https://host/mcp/<token>`.
- **Claude Code:**
  `claude mcp add --transport http codesculpt https://host/mcp --header "Authorization: Bearer <token>"`
- **Cursor:** in the MCP settings file (`~/.cursor/mcp.json`, or `.cursor/mcp.json` in a project):
  ```json
  { "mcpServers": { "codesculpt": { "url": "https://host/mcp", "headers": { "Authorization": "Bearer <token>" } } } }
  ```
- **VS Code:** in `.vscode/mcp.json`:
  ```json
  { "servers": { "codesculpt": { "type": "http", "url": "https://host/mcp", "headers": { "Authorization": "Bearer <token>" } } } }
  ```
- **ChatGPT:** turn on developer mode (Settings, Apps and Connectors, Advanced), create a
  connector with the URL and no authentication, using `https://host/mcp/<token>` for a private
  server. ChatGPT may ask before each call of a tool that is not read-only.

The agent sees the tools and the server's short instructions; files it exports arrive as links
the person can click.

## Not included

- OAuth (use a token header or the token URL).
- Server-to-client streams (`GET` SSE), resumable streams, and `resources/*`: the server only
  answers requests, which is all these tools need.
- Sessions shared between instances or kept across restarts.
- `.blend` import and export, and the path-traced `.studio.png` (over MCP a `.png` name, also
  `x.studio.png`, renders the quick preview, as on stdio). Use the CLI for those.

## Related

- [How to connect AI agents](connect-ai-agents.md) (local stdio MCP, CLI, sandboxes)
- [How to deploy the HTTP API (`codesculpt-server`)](deploy-http-server.md)
- [Reference: MCP, JS/TS and HTTP APIs](../reference/apis.md)
