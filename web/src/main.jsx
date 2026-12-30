import React from "react";
import { createRoot } from "react-dom/client";
import "./style.css";
import "./components/Tasks.css";
import App from "./App.jsx";
import { LocaleProvider } from "./LocaleProvider.jsx";
createRoot(document.getElementById("root")).render(<LocaleProvider><App /></LocaleProvider>);
