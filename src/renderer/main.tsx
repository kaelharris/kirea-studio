import React from "react";
import ReactDOM from "react-dom/client";
import { isTauri } from "@tauri-apps/api/core";
import { App } from "./App";
import { initializeNativeBridge } from "./app/nativeBootstrap";
import "./index.css";

void initializeNativeBridge().catch((error: unknown) => {
  console.error("Kirea native bootstrap failed", error);
});

const root = document.getElementById("root");
if (!root) throw new Error("The Kirea application root element is missing.");

const app = isTauri() && !window.kirea ? (
  <main className="flex min-h-screen items-center justify-center bg-bg px-6 text-fg">
    <section
      role="alert"
      className="w-full max-w-xl rounded-2xl border border-border bg-surface p-8 shadow-2xl"
    >
      <p className="font-mono text-xs uppercase tracking-[0.18em] text-fg-subtle">
        Kirea Studio · Rust preview
      </p>
      <h1 className="mt-4 text-2xl font-semibold">Native bridge in progress</h1>
      <p className="mt-3 text-sm leading-6 text-fg-subtle">
        This preview does not yet support the workspace API or access your
        existing profile. Use the Electron app until the Tauri bridge is
        qualified.
      </p>
    </section>
  </main>
) : (
  <App />
);

ReactDOM.createRoot(root).render(<React.StrictMode>{app}</React.StrictMode>);

