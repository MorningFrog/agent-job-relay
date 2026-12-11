import zhCN from "./zh-CN.js";

export const defaultLocale = "en";
export const localeStorageKey = "ajr.web.locale";

export function resolveLocale(saved, languages) {
  if (saved === "en" || saved === "zh-CN") return saved;
  for (const language of languages) {
    try {
      const locale = new Intl.Locale(language);
      if (locale.language === "en") return "en";
      if (locale.language === "zh" && locale.maximize().script === "Hans") return "zh-CN";
    } catch {
      // Ignore malformed browser preferences.
    }
  }
  return defaultLocale;
}

export function translator(locale) {
  const catalog = locale === "zh-CN" ? zhCN : {};
  return (message, values) => {
    const template = Object.hasOwn(catalog, message) ? catalog[message] : message;
    return values ? template.replace(/\{(\w+)\}/g, (match, name) => (
      Object.hasOwn(values, name) ? String(values[name] ?? "") : match
    )) : template;
  };
}

export const english = translator(defaultLocale);

// Translate client errors at render time, even if they predate a language change.
export class LocalizedError extends Error {
  constructor(message, values) {
    super(english(message, values));
    this.displayMessage = message;
    this.values = values;
  }
}

export function displayError(error, t) {
  return error instanceof LocalizedError ? t(error.displayMessage, error.values) : error?.message ?? error;
}
