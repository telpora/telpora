import React from "react";
import ReactDOM from "react-dom/client";
import { registerClipboardWriter } from "@telpora/ui";
import "./index.css";
import { App } from "./app";
import { writeClipboardText } from "./lib/ipc";
import { applyPlatformClasses } from "./lib/platform";
import { Sentry, initDesktopSentry } from "./lib/sentry";

applyPlatformClasses();
registerClipboardWriter(writeClipboardText);
initDesktopSentry();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Sentry.ErrorBoundary
      fallback={({ resetError }) => (
        <div className="flex h-dvh w-full flex-col items-center justify-center gap-3 bg-background p-6 text-center text-foreground">
          <div className="text-sm font-semibold">Something went wrong in Telpora Desktop</div>
          <p className="max-w-sm text-xs text-muted-foreground">
            An unexpected UI error occurred. Reloading the workbench usually recovers cleanly.
          </p>
          <button
            type="button"
            onClick={() => resetError()}
            className="rounded-lg bg-foreground px-3 py-1.5 text-xs font-medium text-background"
          >
            Reload Workbench
          </button>
        </div>
      )}
    >
      <App />
    </Sentry.ErrorBoundary>
  </React.StrictMode>,
);
