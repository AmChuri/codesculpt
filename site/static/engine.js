// Promise API over the engine worker (static/worker.js). Used by the playground and the self-test.

/** The examples' files from the page JSON ({name: text, or a base64 data: URL for a binary file})
 *  as a Map name -> Uint8Array, ready for run(). */
export function assetMap(assets) {
  const enc = new TextEncoder();
  return new Map(Object.entries(assets).map(([name, t]) => {
    const m = /^data:[^,;]*;base64,/.exec(t);
    if (!m) return [name, enc.encode(t)];
    const bin = atob(t.slice(m[0].length));
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    return [name, bytes];
  }));
}

export class Engine {
  constructor() {
    this.seq = 0;
    this.pending = new Map();
    this.readyMs = null;
    this.ready = new Promise((resolve, reject) => { this._ready = resolve; this._fail = reject; });
    this.ready.catch(() => {}); // callers that never await ready still get errors through run()
    try {
      this.worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
    } catch (err) {
      this._fail(new Error("this browser cannot start module workers: " + err.message));
      return;
    }
    this.worker.onmessage = (ev) => this._onMessage(ev.data);
    this.worker.onerror = (ev) => {
      const err = new Error(ev.message || "the engine worker failed to start");
      this.failed = err;
      this._fail(err);
      for (const p of this.pending.values()) p.reject(err);
      this.pending.clear();
    };
  }

  _onMessage(msg) {
    if (msg.type === "ready") { this.readyMs = msg.ms; this._ready(msg); return; }
    if (msg.type === "fatal") { this._fail(new Error(msg.message)); return; }
    const p = this.pending.get(msg.id);
    if (!p) return;
    this.pending.delete(msg.id);
    if (msg.type === "error") p.reject(new Error(msg.message));
    else p.resolve(msg);
  }

  _call(msg) {
    if (!this.worker || this.failed) return Promise.reject(this.failed || new Error("engine unavailable"));
    const id = ++this.seq;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.worker.postMessage({ ...msg, id });
    });
  }

  /** Evaluate a script (strict, terse). assets: Map name -> Uint8Array; params: {name: value} for its param()s. */
  run(code, assets = new Map(), params = {}) {
    return this._call({ type: "run", code, assets: [...assets].map(([n, b]) => [n, b.slice()]), params });
  }

  /** Export the last successful run: glb | stl | 3mf | bambu.3mf | html | studio.png. `file` names a
   *  customizer page's downloads (an .html of a script with param()s). */
  async export(format, file) {
    const r = await this._call({ type: "export", format, file });
    return r.bytes;
  }

  /** As export(), also telling whether the .html is a customizer page: {bytes, customizer}. */
  exportFile(format, file) {
    return this._call({ type: "export", format, file });
  }
}
