import { z } from "zod";

// Mirrors the server's rules (crates/obsync/src/domain); the server decides.

/** `^[a-z0-9][a-z0-9-]{1,31}$` */
export const userName = z.string().regex(/^[a-z0-9][a-z0-9-]{1,31}$/);

/** 1–100 characters after trimming. */
export const displayText = z
  .string()
  .trim()
  .min(1)
  .refine((v) => [...v].length <= 100);

/** Up to 1000 characters; empty means none. */
export const noteText = z
  .string()
  .trim()
  .refine((v) => [...v].length <= 1000);

/** `^[a-z0-9][a-z0-9._-]{1,31}$` */
export const adminName = z.string().regex(/^[a-z0-9][a-z0-9._-]{1,31}$/);
