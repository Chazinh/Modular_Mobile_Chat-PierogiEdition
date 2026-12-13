const TRYCLOUDFLARE_HOST_RE = /^[a-z0-9-]+\.trycloudflare\.com$/i;

function jsonResponse(data, status = 200, extraHeaders = {}) {
  return new Response(JSON.stringify(data), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      ...extraHeaders,
    },
  });
}

async function safeEqual(a, b) {
  if (typeof a !== "string" || typeof b !== "string") return false;
  const enc = new TextEncoder();
  const [da, db] = await Promise.all([
    crypto.subtle.digest("SHA-256", enc.encode(a)),
    crypto.subtle.digest("SHA-256", enc.encode(b)),
  ]);
  if (typeof crypto.subtle.timingSafeEqual === "function") {
    return crypto.subtle.timingSafeEqual(da, db);
  }
  const va = new Uint8Array(da);
  const vb = new Uint8Array(db);
  if (va.length !== vb.length) return false;
  let diff = 0;
  for (let i = 0; i < va.length; i++) diff |= va[i] ^ vb[i];
  return diff === 0;
}

export function validateUpstream(raw) {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  let parsed;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }
  if (parsed.protocol !== "https:") return null;
  if (parsed.username !== "" || parsed.password !== "") return null;
  if (parsed.port !== "") return null;
  if (parsed.search !== "" || parsed.hash !== "") return null;
  if (parsed.pathname !== "/") return null;
  if (!TRYCLOUDFLARE_HOST_RE.test(parsed.hostname)) return null;
  if (trimmed.replace(/\/+$/, "") !== parsed.origin) return null;
  return parsed.origin;
}

// Strongly consistent upstream registry so edge PoPs (e.g. GRU) never cache a dead trycloudflare.com URL for 60s.
export class UpstreamState {
  constructor(ctx) {
    this.ctx = ctx;
  }

  async fetch(request) {
    if (request.method === "GET") {
      const record = await this.ctx.storage.get("record");
      return jsonResponse({ found: record !== undefined, record: record ?? null }, 200);
    }
    if (request.method === "PUT") {
      const record = await request.json();
      await this.ctx.storage.put("record", record);
      return jsonResponse({ ok: true, record }, 200);
    }
    if (request.method === "DELETE") {
      const cleared = { cleared: true, updatedAt: new Date().toISOString() };
      await this.ctx.storage.put("record", cleared);
      return jsonResponse({ ok: true, record: cleared }, 200);
    }
    return jsonResponse({ error: "Method not allowed" }, 405);
  }
}

function getUpstreamStub(env) {
  if (!env?.UPSTREAM_DO) return null;
  return env.UPSTREAM_DO.get(env.UPSTREAM_DO.idFromName("global"));
}

async function readUpstreamRecord(env) {
  const stub = getUpstreamStub(env);
  if (stub) {
    const resp = await stub.fetch("https://upstream-state/");
    if (resp.ok) {
      const data = await resp.json();
      if (data.found) {
        return data.record?.cleared ? null : data.record;
      }
      // First read after migration: seed DO from legacy KV if present.
      const legacy = env.STATE ? await env.STATE.get("upstream", "json") : null;
      if (legacy?.upstream) {
        await stub.fetch("https://upstream-state/", {
          method: "PUT",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(legacy),
        });
        return legacy;
      }
      return null;
    }
  }
  return env.STATE ? await env.STATE.get("upstream", "json") : null;
}

async function writeUpstreamRecord(env, record) {
  const stub = getUpstreamStub(env);
  if (stub) {
    await stub.fetch("https://upstream-state/", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(record),
    });
  }
  if (env.STATE) {
    await env.STATE.put("upstream", JSON.stringify(record));
  }
}

async function clearUpstreamRecord(env) {
  const stub = getUpstreamStub(env);
  if (stub) {
    await stub.fetch("https://upstream-state/", { method: "DELETE" });
  }
  if (env.STATE) {
    await env.STATE.delete("upstream");
  }
}

const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export default {
  async fetch(request, env) {
    const url = new URL(request.url);

    if (url.pathname === "/_admin/upstream" && (request.method === "POST" || request.method === "DELETE")) {
      const token = request.headers.get("X-Admin-Token") || "";
      if (!env.ADMIN_TOKEN || !(await safeEqual(token, env.ADMIN_TOKEN))) {
        return jsonResponse({ ok: false, error: "Unauthorized" }, 401);
      }

      if (request.method === "DELETE") {
        await clearUpstreamRecord(env);
        return jsonResponse({ ok: true, cleared: true }, 200);
      }

      let body;
      try {
        body = await request.json();
      } catch {
        return jsonResponse({ ok: false, error: "Invalid JSON body" }, 400);
      }

      const upstream = validateUpstream(body?.upstream);
      if (!upstream) {
        return jsonResponse(
          { ok: false, error: "Invalid upstream; expected https://<sub>.trycloudflare.com" },
          400
        );
      }

      const updatedAt = new Date().toISOString();
      await writeUpstreamRecord(env, { upstream, updatedAt });
      return jsonResponse({ ok: true, upstream, updatedAt }, 200);
    }

    if (request.method === "GET" && url.pathname === "/health") {
      const record = await readUpstreamRecord(env);
      if (!record?.upstream) {
        return jsonResponse(
          { ok: false, status: "offline", error: "Colab GPU offline" },
          503
        );
      }

      try {
        const resp = await fetch(`${record.upstream}/health`, {
          method: "GET",
          signal: AbortSignal.timeout(8000),
        });
        if (resp.ok) {
          return jsonResponse({ ok: true, status: "ok" }, 200);
        }
        return jsonResponse(
          { ok: false, status: "loading_or_offline", upstreamStatus: resp.status },
          503
        );
      } catch {
        return jsonResponse(
          { ok: false, status: "loading_or_offline", upstreamStatus: 0 },
          503
        );
      }
    }

    const isProxyRoute =
      (request.method === "GET" && url.pathname === "/v1/models") ||
      (request.method === "POST" && url.pathname === "/v1/chat/completions") ||
      (request.method === "POST" && url.pathname === "/v1/completions");

    if (isProxyRoute) {
      const auth = request.headers.get("Authorization") || "";
      const match = auth.match(/^Bearer\s+(.+)$/i);
      const providedKey = match ? match[1] : "";
      if (!env.LLM_API_KEY || !(await safeEqual(providedKey, env.LLM_API_KEY))) {
        return jsonResponse(
          { error: { message: "Unauthorized", code: "UNAUTHORIZED" } },
          401
        );
      }

      let record = await readUpstreamRecord(env);
      if (!record?.upstream) {
        return jsonResponse(
          { error: { message: "Colab GPU offline", code: "COLAB_OFFLINE" } },
          503
        );
      }

      const forwardHeaders = new Headers();
      for (const name of ["Content-Type", "Authorization", "Accept"]) {
        const val = request.headers.get(name);
        if (val !== null) forwardHeaders.set(name, val);
      }

      const bodyBytes =
        request.method === "GET" || request.method === "HEAD"
          ? undefined
          : await request.arrayBuffer();

      const retryDelayMs = Number(env.TUNNEL_RETRY_DELAY_MS ?? 1200);
      let upstreamResp = null;

      for (let attempt = 0; attempt < 2; attempt++) {
        if (attempt > 0) {
          await delay(retryDelayMs);
          record = await readUpstreamRecord(env);
          if (!record?.upstream) {
            return jsonResponse(
              { error: { message: "Colab GPU offline", code: "COLAB_OFFLINE" } },
              503
            );
          }
        }

        const targetUrl = `${record.upstream}${url.pathname}${url.search}`;
        try {
          upstreamResp = await fetch(targetUrl, {
            method: request.method,
            headers: forwardHeaders,
            body: bodyBytes,
          });
        } catch {
          if (attempt === 0) continue;
          return jsonResponse(
            { error: { message: "Colab tunnel unreachable", code: "COLAB_TUNNEL_UNREACHABLE" } },
            502
          );
        }

        if (upstreamResp.status !== 530) {
          break;
        }
        try {
          await upstreamResp.body?.cancel();
        } catch {
          // ignore
        }
      }

      if (!upstreamResp || upstreamResp.status === 530) {
        return jsonResponse(
          {
            error: {
              message:
                "Túnel Cloudflare do Colab indisponível (HTTP 530 / 1033). Aguarde o watchdog reconectar ou reinicie start-gemma4.bat.",
              code: "COLAB_TUNNEL_530",
              upstreamStatus: 530,
            },
          },
          503
        );
      }

      const respHeaders = new Headers(upstreamResp.headers);
      respHeaders.set("Cache-Control", "no-cache");
      respHeaders.set("X-Accel-Buffering", "no");

      return new Response(upstreamResp.body, {
        status: upstreamResp.status,
        headers: respHeaders,
      });
    }

    return jsonResponse({ error: { message: "Not found", code: "NOT_FOUND" } }, 404);
  },
};
