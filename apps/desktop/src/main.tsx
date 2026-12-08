import React from "react";
import ReactDOM from "react-dom/client";
import { registerClipboardWriter } from "@telpora/ui";
import "./index.css";
import { App } from "./app";
import { writeClipboardText } from "./lib/ipc";
import { applyPlatformClasses } from "./lib/platform";

applyPlatformClasses();
registerClipboardWriter(writeClipboardText);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
