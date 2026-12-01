// The page's words, in the language the gateway chose (`language` on
// `GET /api/config`). The browser's own language is not asked: the gateway's
// config decides, and English is what a page that never heard from it speaks.
//
// `en.ts` is the source table. The Chinese tables are typed against its keys, so
// a missing or stray key fails the build, and each is translated from the
// English rather than from the other (AGENTS.md). A `{name}` in a text is filled
// from `t`'s second argument, which the English text's placeholders type.
//
// Set once, before the first render (main.tsx), and in the paint worker from its
// `init` (desktopPainterWorker.ts): nothing re-renders on a change, because
// there is none in a page's life.

import { en } from "./en.ts";
import { zhCN } from "./zh-CN.ts";
import { zhTW } from "./zh-TW.ts";

export type Language = "en" | "zh-CN" | "zh-TW";

export type MessageKey = keyof typeof en;

/** A translation: every key of the English table, each a string. */
export type Messages = Record<MessageKey, string>;

const TABLES: Record<Language, Messages> = {
  en,
  "zh-CN": zhCN,
  "zh-TW": zhTW,
};

export const LANGUAGES = Object.keys(TABLES) as Language[];

let current: Language = "en";

export function isLanguage(value: unknown): value is Language {
  return typeof value === "string" && Object.hasOwn(TABLES, value);
}

/** Chooses the page's language, and says so on `<html lang>` where there is one. */
export function setLanguage(lang: Language): void {
  current = lang;
  // A worker has no document, and a test's stand-in may have no root.
  const root =
    typeof document === "undefined" ? undefined : document.documentElement;
  if (root) {
    root.lang = lang;
  }
}

export function language(): Language {
  return current;
}

/** The names of the `{placeholders}` in a text. */
type Placeholders<S extends string> =
  S extends `${string}{${infer Name}}${infer Rest}`
    ? Name | Placeholders<Rest>
    : never;

/** The keys whose text has no placeholders, which a table of keys can hold. */
export type PlainKey = {
  [K in MessageKey]: [Placeholders<(typeof en)[K]>] extends [never] ? K : never;
}[MessageKey];

type Vars<K extends MessageKey> = Record<
  Placeholders<(typeof en)[K]>,
  string | number
>;

/** Fills `{name}` in `text` from `vars`; a name `vars` lacks stays as written. */
export function fill(
  text: string,
  vars: Record<string, string | number> = {},
): string {
  return text.replace(/\{(\w+)\}/g, (whole, name: string) =>
    Object.hasOwn(vars, name) ? String(vars[name]) : whole,
  );
}

/** `key`'s text in the page's language, its placeholders filled from `vars`. */
export function t<K extends MessageKey>(
  key: K,
  ...vars: [Placeholders<(typeof en)[K]>] extends [never] ? [] : [Vars<K>]
): string {
  return fill(TABLES[current][key], vars[0]);
}

/** `key`'s table in every language, for the test that holds them together. */
export function textsOf(key: MessageKey): Record<Language, string> {
  return {
    en: TABLES.en[key],
    "zh-CN": TABLES["zh-CN"][key],
    "zh-TW": TABLES["zh-TW"][key],
  };
}
