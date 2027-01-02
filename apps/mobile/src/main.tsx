import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
// First, so an enter or leave of demo mode (X123) settles before the app's store reads storage.
import { inDemo, leaveDemo } from "./lib/demo";
import App from "./App";
import { Crash } from "./components/Crash";
import { installDemo } from "./lib/demoIpc";
import { watchTextScale } from "./lib/textScale";
import "./index.css";

// Webview problems go to the app log.
for (const level of ["warn", "error"] as const) {
  const orig = console[level].bind(console);
  console[level] = (...args: unknown[]) => {
    orig(...args);
    const text = args.map((a) => (a instanceof Error ? `${a.message}\n${a.stack}` : typeof a === "string" ? a : JSON.stringify(a))).join(" ");
    void invoke("log_js", { level, message: text }).catch(() => {});
  };
}
window.addEventListener("error", (e) => console.error(e.error ?? e.message));
window.addEventListener("unhandledrejection", (e) => console.error(e.reason));

// Demo mode (X123): the demo Mac answers in place of real Macs.
if (inDemo()) installDemo(() => leaveDemo());

// The iOS text size (1DE-69), read before anything of the app's is drawn.
watchTextScale();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Crash>
      <App />
    </Crash>
  </StrictMode>,
);
