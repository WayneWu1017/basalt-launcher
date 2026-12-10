// Injected into every frame of the control window. It does nothing in the top page. Inside the embedded
// Basalt page it asks the launcher for the API key and, when the stored one differs, stores it and reloads.
(function () {
  if (window === window.top) return;
  const PARENT = "http://tauri.localhost";
  window.addEventListener("message", (event) => {
    if (event.source !== window.parent || event.origin !== PARENT) return;
    const data = event.data;
    if (!data || data.type !== "basalt-launcher:key" || typeof data.key !== "string") return;
    if (sessionStorage.getItem("basalt.key") === data.key) return;
    sessionStorage.setItem("basalt.key", data.key);
    location.reload();
  });
  window.parent.postMessage({ type: "basalt-launcher:need-key" }, PARENT);
})();