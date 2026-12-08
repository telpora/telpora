import React from "react";
import ReactDOM from "react-dom/client";
import { registerClipboardWriter } from "@telpora/ui";
import "./index.css";
import { writeClipboardText } from "./lib/ipc";
import { applyPlatformClasses } from "./lib/platform";
import { TrayApp } from "./tray-app";

applyPlatformClasses();
registerClipboardWriter(writeClipboardText);

ReactDOM.createRoot(document.getElementById("tray-root")!).render(
  <React.StrictMode>
    <TrayApp />
  </React.StrictMode>,
);
