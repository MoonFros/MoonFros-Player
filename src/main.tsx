import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./styles.css";

// This is a desktop app, not a web page: no browser context menu, no accidental
// text selection, no drag-and-drop navigation away from the app.
window.addEventListener("contextmenu", (event) => event.preventDefault());
document.addEventListener("dragstart", (event) => {
  const target = event.target as HTMLElement | null;
  if (target?.closest("input, textarea")) return;
  event.preventDefault();
});

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>
);
