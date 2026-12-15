import React from "react";
import ReactDOM from "react-dom/client";
import { isTauri } from "@tauri-apps/api/core";
import { App } from "./App";
import { initializeNativeBridge } from "./app/nativeBootstrap";
import { NativeCreateApp } from "./app/NativeCreateApp";
import { installNativeCreateBridge } from "./app/nativeDesktop";
import "./index.css";

void initializeNativeBridge().catch((error: unknown) => {
  console.error("Kirea native bootstrap failed", error);
});

const root = document.getElementById("root");
if (!root) throw new Error("The Kirea application root element is missing.");

const nativeRuntime = isTauri();
if (nativeRuntime) installNativeCreateBridge();
const app = nativeRuntime ? <NativeCreateApp /> : <App />;

ReactDOM.createRoot(root).render(<React.StrictMode>{app}</React.StrictMode>);

