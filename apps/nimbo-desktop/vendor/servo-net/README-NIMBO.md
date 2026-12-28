# Nimbo vendor: servo-net 0.9.0

Upstream: Servo Project Developers, MPL-2.0. The published crate was downloaded
from https://static.crates.io/crates/servo-net/servo-net-0.9.0.crate .

Published crate SHA-256 (matches the previous desktop Cargo.lock):
`4e4a81cdfd98a2462d0aa61223048c4a33cced3839b14f63034b988c8173456f`.

Published VCS revision: `d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`,
path `components/net` (recorded in .cargo_vcs_info.json).

Local changes to published code:

- `request_interceptor.rs`: populate `WebResourceRequest.url` from
  `request.current_url()` rather than the original URL. This lets the
  embedder check the actual URL to be contacted for every redirect.
- `nimbo_loopback.rs`, `lib.rs`, `connector.rs` and
  `websocket_loader.rs`: force HTTP(S) and WebSocket lab connections to
  numeric loopback socket addresses; special-use localhost names are pinned
  to IPv4/IPv6 loopback rather than resolved through DNS or host overrides.
  The lab transport lock stays on by default, also in an experimental
  public-web build. Since 28/12/2026 the desktop lifts it at runtime with
  `allow_public_network()` only in a process that checked its own token and
  runs inside Nimbo's AppContainer, where Windows itself denies loopback and
  the local network. Requests are still validated at the embedder gate.

- `protocols/file.rs` and `filemanager_thread.rs`: deny renderer-driven
  local paths in the laboratory, including file selection/upload. Removed
  the path-backed file store/open routines; in-memory Blobs and slices stay
  supported. Opening file URLs or form uploads will require a trusted broker
  that retains a user-selected read handle, binds grants to an authenticated
  channel, and supports revocation. Nimbo's own trusted import dialogs are
  unaffected. `nimbo_handle_proof.rs` is a test-only demonstration of
  handle identity under rename/replacement and channel-scoped revocation,
  not an implemented file broker.
- `request_interceptor.rs` and `nimbo_interception.rs`: closed or stalled
  reply channels and invalid response sequences now fail closed. Only the
  embedder's explicit `DoNotIntercept` before a synthetic response can
  authorize the request to continue; completed synthetic responses do not.
  This does not authenticate a renderer's claimed origin or pipeline ID.

- `nimbo_download_response.rs` and `http_loader.rs`: experimental trusted
  single-offer broker for loopback HTTP 200 top-level GET attachments.
  Browser consent precedes streaming the original body into the trusted
  sink; no repeated GET or renderer bytes. Declined, unsupported and cached
  attachments are cancelled. Scope is explicit-length or chunked identity
  responses; not a general-purpose download manager or sandbox. Inside the
  AppContainer (lock lifted) public attachments are allowed too, and the
  browser hands the bytes to the broker, which owns the Save dialog and the
  file.

The published dependency manifest, test fixtures, and lockfile are retained;
the original self-signed certificate/key are upstream synthetic test-only
fixtures and must never be used for real TLS. LICENSE-MPL is included locally.

Nimbo's external browsing gate remains closed. Redirect policy is not process
isolation or a file/network broker; the public-web release gate still applies.

## Blob capability IPC scope

Nimbo patches the same published `servo-net-traits` wire types throughout
the desktop dependency graph. The resource thread now checks that a
refresh request presents an outstanding token for the exact original Blob
ID; a different ID, invalid token, or vanished claimant cannot mint a
replacement. Revocation requires the same scope. The backing entry stores
at most 4096 live claims; initial issuance refuses a revoked requested URL.
A valid pre-existing token can refresh after URL revocation.

This closes an unchecked refresh IPC path (and its invalid-ID panic). It
does not authenticate pipeline/origin, protect other messages from the
shared ResourceManager channels, or repair upstream nested-slice data
access semantics. Those remain mandatory work before public-web.

## Trusted cookie/cache administration channel

The ResourceManager now has separate public/private administrative receivers
whose senders are retained only by the trusted `ResourceThreads` instance
and skipped by serde. Servo's content bootstrap serializes InitialScriptState
with a ResourceThreads clone, but the admin sender is absent. The trusted
network/site-data managers route cookie and cache administration through the
admin methods. Renderer-shared channels cannot use privileged CookieSource::HTTP
or emit embedder cookie-operation callbacks. Normal document.cookie and
CookieStore NonHTTP requests continue on their existing channel. WebDriver's
privileged cookie operations in a renderer are intentionally denied in this
laboratory; an authenticated trusted automation path is future work.

This is receiver-bound administration only. The ordinary renderer still
claims its own URLs/pipeline IDs, and other shared request classes (including
history, shutdown, service-worker mediators and HTTP fetch) require a broader
authenticated broker. No public browsing is authorized.

## Renderer request ingress and origin registry experiment

The shared ResourceManager fetch/redirect/WebSocket paths now remove
renderer-supplied transport-owned Cookie, Host, Proxy-*, Origin, Referer,
framing and Fetch/WebSocket metadata headers before downstream loaders
derive their own. Explicit application Authorization remains supported.
Malformed request mode/channel pairs, missing origin/client invariants,
preload origin assertion mismatches, absent keepalive pipeline, excessive
redirect chains, and URL-embedded usernames/passwords are denied before
running the loader. The WebSocket handshake uses the originating document's
claim rather than the destination URL as Origin.

This is structural defense and does **not** authenticate the supplied
origin/client/pipeline/WebView fields. Browser-managed cookies and HTTP auth
still operate in the loopback laboratory. The test-only
`nimbo_origin_registry_lab.rs` demonstrates receiver-bound origin, pipeline
generation and revocation checks, but is not active runtime authority.
To make it real, trusted Constellation must allocate the channel before
content bootstrap, register only trusted pipeline commits with the broker,
route fetch/cookie/worker messages through that scoped channel, revoke on
pipeline/process exit, and deny unknown/stale receivers. Public web remains
locked until this is tested with an actual restricted renderer.

### Cache HTTP de engine temporário

A seleção de caminho em `disk_cache.rs` aplica `nimbo_disk_cache_policy.rs`: não abrir cache HTTP em disco se `temporary_storage` estiver ativo. Isso protege o modo privado do Nimbo sem desativar o armazenamento temporário necessário aos demais componentes do engine. O cache em memória fica disponível; configurações de cache persistente não mudam. Testes da política são incluídos na biblioteca desktop. A prova nativa usa diretórios sintéticos descartáveis. Não é uma alegação de que toda atividade privada não gere arquivos temporários.
