// Tiny loader for sculpta.wasm (no wasm-bindgen). Works in browsers, workers, Node and Deno.
//
//   import { loadSculpta } from "./sculpta.mjs";
//   const sculpta = await loadSculpta(fetch("/sculpta.wasm"));
//   const r = sculpta.eval(script);           // { ok, text }
//   const glb = sculpta.glb();                 // Uint8Array
//   const png = sculpta.render(800);           // Uint8Array (PNG)

export async function loadSculpta(source) {
  const src = await source;
  const { instance } = src instanceof Response
    ? await WebAssembly.instantiateStreaming(src, {})
    : await WebAssembly.instantiate(src, {});
  const w = instance.exports;
  const bytes = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const text = () => new TextDecoder().decode(bytes(w.sculpta_text_ptr(), w.sculpta_text_len()));
  return {
    eval(script, { coarse = 1 } = {}) {
      const data = new TextEncoder().encode(script);
      const p = w.sculpta_alloc(data.length);
      new Uint8Array(w.memory.buffer, p, data.length).set(data);
      const ok = w.sculpta_eval(p, data.length, coarse) === 1;
      w.sculpta_free(p, data.length);
      return { ok, text: text() };
    },
    glb() {
      const n = w.sculpta_glb();
      return bytes(w.sculpta_out_ptr(), n);
    },
    render(size = 800, viewMask = 0) {
      const n = w.sculpta_render(size, viewMask);
      return bytes(w.sculpta_out_ptr(), n);
    },
    poses(size = 600) {
      const n = w.sculpta_poses(size);
      return bytes(w.sculpta_out_ptr(), n);
    },
  };
}
