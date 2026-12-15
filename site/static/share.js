// Share links: the script lives in the URL hash, never on a server.
//   #z=<base64url(deflate-raw(utf8))>   when CompressionStream is available
//   #s=<base64url(utf8)>                otherwise
//   #ex=<example id>                    an example by name
function b64url(bytes) {
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function unb64url(s) {
  const b = atob(s.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((s.length + 3) % 4));
  const out = new Uint8Array(b.length);
  for (let i = 0; i < b.length; i++) out[i] = b.charCodeAt(i);
  return out;
}

async function pipe(bytes, stream) {
  return new Uint8Array(await new Response(new Blob([bytes]).stream().pipeThrough(stream)).arrayBuffer());
}

export async function encodeScript(code) {
  const bytes = new TextEncoder().encode(code);
  if (typeof CompressionStream === "function") {
    try { return "z=" + b64url(await pipe(bytes, new CompressionStream("deflate-raw"))); } catch { /* fall through */ }
  }
  return "s=" + b64url(bytes);
}

/** Read a location.hash: {code} for a shared script, {example} for #ex=, or {} */
export async function decodeHash(hash) {
  const q = new URLSearchParams(String(hash || "").replace(/^#/, ""));
  if (q.has("z")) {
    if (typeof DecompressionStream !== "function") throw new Error("this browser cannot open compressed share links");
    const bytes = await pipe(unb64url(q.get("z")), new DecompressionStream("deflate-raw"));
    return { code: new TextDecoder().decode(bytes) };
  }
  if (q.has("s")) return { code: new TextDecoder().decode(unb64url(q.get("s"))) };
  if (q.has("ex")) return { example: q.get("ex") };
  return {};
}
