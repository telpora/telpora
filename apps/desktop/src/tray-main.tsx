import React from "react";
import ReactDOM from "react-dom/client";
import "./index.css";
import { applyPlatformClasses } from "./lib/platform";
import { TrayApp } from "./tray-app";

applyPlatformClasses();

ReactDOM.createRoot(document.getElementById("tray-root")!).render(
  <React.StrictMode>
    <TrayApp />
  </React.StrictMode>,
);
