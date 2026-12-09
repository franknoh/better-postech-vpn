import * as React from "react";
import { createRoot } from "react-dom/client";
import "@bpvpn/ui/fonts";
import "./styles.css";
import { App } from "./App";

async function boot() {
  // Outside Tauri (browser preview, screenshots) an in-memory backend stands in.
  if (!("__TAURI_INTERNALS__" in window)) {
    const { installMockBackend } = await import("./mocks/backend");
    installMockBackend(new URLSearchParams(location.search));
  }
  createRoot(document.getElementById("root")!).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
}

boot();
