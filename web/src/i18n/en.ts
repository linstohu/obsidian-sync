// English resources. The shape of this object is the reference: every
// other language must provide exactly the same keys (checked by the type
// of `zh-CN.ts` and by `i18n.test.ts`).
export const en = {
  app: {
    name: "obsync",
    loading: "Loading…",
  },
  language: {
    label: "Language",
    en: "English",
    "zh-CN": "简体中文",
  },
  errors: {
    title: "Something went wrong",
    retry: "Try again",
    unknown: "Unexpected error ({{code}}). Try again; if it persists, check the server logs.",
    network: "Cannot reach obsync. Check your connection and try again.",
    http_error: "The server answered with an error ({{status}}).",
    internal: "Internal server error. The details are in the server logs.",
    unavailable: "Temporarily unavailable. Try again in a moment.",
    not_found: "Not found. It may have been deleted.",
    unauthenticated: "Your session has ended. Sign in again.",
    password_change_required: "Set a new password before continuing.",
    reauth_required: "Confirm your password to continue.",
    invalid_credentials: "Wrong username or password.",
    login_locked:
      "Too many failed attempts from this address. Try again in {{retry_after_seconds}} seconds.",
    password_unchanged: "The new password must differ from the current one.",
    password_too_short: "Use at least {{min_length}} characters.",
    password_too_weak: "This password is too easy to guess.",
    invalid_username: "Use 3–32 lowercase letters, digits, “-” or “_”, starting with a letter.",
    invalid_field: "Check the highlighted field.",
    invalid_body: "The request was not understood.",
    invalid_query: "The request was not understood.",
    already_exists: "That name is already taken.",
    conflict: "It changed meanwhile. Reload and try again.",
    ambiguous: "More than one match. Be more specific.",
    cannot_delete_self: "You cannot delete your own account.",
    last_admin: "At least one administrator must remain.",
    user_has_vaults: "Delete or move this user's vaults first.",
    vault_state: "Not possible in the vault's current state.",
    origin_mismatch: "Request refused: open the console from its own address.",
    unsupported_media_type: "The request was not understood.",
    https_required: "Open the console over HTTPS.",
  },
} as const;
