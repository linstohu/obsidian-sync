import type { en } from "./en";

type Strings<T> = { readonly [K in keyof T]: T[K] extends string ? string : Strings<T[K]> };

/** What every language provides: the keys of the English resources. */
export type Resources = Strings<typeof en>;

export const LANGUAGES = ["en", "zh-CN"] as const;
export type Language = (typeof LANGUAGES)[number];
