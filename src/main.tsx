import React from "react";
import ReactDOM from "react-dom/client";
import "@fontsource-variable/figtree";
import "./styles.css";
import App from "./App";
import { TalkOverlay } from "./overlay";

const isOverlay = new URLSearchParams(location.search).has("overlay");

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    {isOverlay ? <TalkOverlay /> : <App />}
  </React.StrictMode>,
);
