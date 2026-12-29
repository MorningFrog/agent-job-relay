import React from "react";
import { createRoot } from "react-dom/client";
import App from "./App.jsx";
import { LocaleProvider } from "./LocaleProvider.jsx";
import "./style.css";
import "./components/ImprovementsShell.css";
createRoot(document.getElementById("root")).render(<LocaleProvider><App /></LocaleProvider>);
