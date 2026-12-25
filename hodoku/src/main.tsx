import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { ToastOverlay } from "@fuzen/ui/tauri/react";
import "./index.css";
import { App } from "./App";

const isOverlay = new URLSearchParams(window.location.search).get("window") === "fuzen-toasts";

if (isOverlay) {
  document.documentElement.dataset.overlay = "true";
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    {isOverlay ? (
      <ToastOverlay
        defaultApp={{
          id: "hodoku",
          name: "Hodoku",
          shortName: "HD",
        }}
      />
    ) : (
      <App />
    )}
  </StrictMode>,
);
