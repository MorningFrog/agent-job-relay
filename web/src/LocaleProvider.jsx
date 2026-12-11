import React, { createContext, useContext, useEffect, useMemo, useState } from "react";
import { defaultLocale, displayError, localeStorageKey, resolveLocale, translator } from "./i18n.js";

function browserLocale() {
  const browser = globalThis.navigator;
  let saved;
  try {
    saved = globalThis.localStorage?.getItem(localeStorageKey);
  } catch {
    // Storage can be unavailable in embedded browsers.
  }
  const languages = browser?.languages?.length ? browser.languages : [browser?.language].filter(Boolean);
  return resolveLocale(saved, languages);
}

function localeTools(locale) {
  const t = translator(locale);
  return {
    locale,
    t,
    date: (time) => time ? new Date(time).toLocaleString(locale) : "—",
    formatError: (error) => displayError(error, t),
  };
}

const LocaleContext = createContext(localeTools(defaultLocale));

export function LocaleProvider({ children, initialLocale }) {
  const [locale, setLocale] = useState(() => initialLocale ?? browserLocale());
  useEffect(() => {
    document.documentElement.lang = locale;
    document.title = translator(locale)("AgentJobRelay · Task manager");
  }, [locale]);

  const value = useMemo(() => ({
    ...localeTools(locale),
    selectLocale(next) {
      setLocale(next);
      try {
        localStorage.setItem(localeStorageKey, next);
      } catch {
        // A language change still applies to the current tab.
      }
    },
  }), [locale]);

  return <LocaleContext.Provider value={value}>{children}</LocaleContext.Provider>;
}

export function useLocale() {
  return useContext(LocaleContext);
}
