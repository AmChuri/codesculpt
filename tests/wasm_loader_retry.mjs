import assert from "node:assert/strict";
import { copyFile, cp, mkdir, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const root = await mkdtemp(join(tmpdir(), "codesculpt-loader-retry-"));
try {
  await cp(new URL("../lib/", import.meta.url), join(root, "lib"), { recursive: true });
  const { loadCodeSculpt } = await import(pathToFileURL(join(root, "lib", "index.mjs")));
  await assert.rejects(loadCodeSculpt(), { code: "ENOENT" });
  await mkdir(join(root, "wasm"));
  await copyFile(new URL("../wasm/codesculpt.wasm", import.meta.url), join(root, "wasm", "codesculpt.wasm"));
  const [first, second] = await Promise.all([loadCodeSculpt(), loadCodeSculpt()]);
  assert.equal(first, second);
  assert.match(first.spec(), /CodeSculpt-Pipe/);

  const path = join(root, "engine #1.wasm");
  await copyFile(join(root, "wasm", "codesculpt.wasm"), path);
  const url = pathToFileURL(path);
  for (const source of [path, url, url.href]) {
    const engine = await loadCodeSculpt(source);
    assert.equal(engine.spec(), first.spec());
  }
} finally {
  await rm(root, { recursive: true, force: true });
}
