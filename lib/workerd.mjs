/**
 * codesculpt/workerd — Zero-boilerplate Cloudflare Workers entrypoint.
 *
 * Selected automatically via the `workerd` export condition in package.json.
 * Statically imports `../wasm/codesculpt.wasm` (matching Wrangler's default `.wasm`
 * CompiledWasm bundling rule) so `evalPipe`, `exportMesh`, `renderPng`,
 * `drawSvg`, `getSpec`, and `loadCodeSculpt()` work with zero setup.
 */

import codesculptWasm from "../wasm/codesculpt.wasm";
import { _setDefaultWasmModule } from "./edge.mjs";

_setDefaultWasmModule(codesculptWasm);

export {
  CodeSculptEngine,
  CodeSculptSession,
  loadCodeSculpt,
  evalPipe,
  exportMesh,
  renderPng,
  drawSvg,
  getSpec,
  getSpecTopic,
} from "./edge.mjs";
