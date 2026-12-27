// Starts the page module, which is written in Rust. This and the bindings that
// wasm-bindgen generates above it are the only JavaScript in ytmcli.
if (window === window.top && !window.ytmcli) {
  window.ytmcli = wasm_bindgen;
  const module = Uint8Array.from(atob("YTMCLI_MODULE"), (c) => c.charCodeAt(0));
  wasm_bindgen({ module_or_path: module }).then(() => {
    // Without both callbacks the query is dropped, and no error is shown.
    const ignore = () => {};
    wasm_bindgen.start((message) => window.ytmcliQuery({ request: message, onSuccess: ignore, onFailure: ignore }));
  });
}
