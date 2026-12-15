import React from "react";
import ReactDOM from "react-dom/client";
import { isTauri } from "@tauri-apps/api/core";
import { App } from "./App";
import { initializeNativeBridge } from "./app/nativeBootstrap";
import { installNativeImageStudioBridge } from "./app/nativeDesktop";
import "./index.css";

void initializeNativeBridge().catch((error: unknown) => {
  console.error("Kirea native bootstrap failed", error);
});

const root = document.getElementById("root");
if (!root) throw new Error("The Kirea application root element is missing.");

if (isTauri()) {
  installNativeImageStudioBridge();
}

ReactDOM.createRoot(root).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>
);

