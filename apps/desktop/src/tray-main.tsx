import React from "react";
import ReactDOM from "react-dom/client";
import "./index.css";
import { TrayApp } from "./tray-app";

ReactDOM.createRoot(document.getElementById("tray-root")!).render(
  <React.StrictMode>
    <TrayApp />
  </React.StrictMode>,
);
