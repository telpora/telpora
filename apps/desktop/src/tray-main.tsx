import React from "react";
import ReactDOM from "react-dom/client";
import { registerClipboardWriter } from "@telpora/ui";
import "./index.css";
import { writeClipboardText } from "./lib/ipc";
import { applyPlatformClasses } from "./lib/platform";
import { Sentry, initDesktopSentry } from "./lib/sentry";
import { TrayApp } from "./tray-app";

applyPlatformClasses();
registerClipboardWriter(writeClipboardText);
initDesktopSentry();

ReactDOM.createRoot(document.getElementById("tray-root")!).render(
  <React.StrictMode>
    <Sentry.ErrorBoundary fallback={<div className="p-4 text-xs text-muted-foreground">Tray error</div>}>
      <TrayApp />
    </Sentry.ErrorBoundary>
  </React.StrictMode>,
);
