// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

/** What the server tells the app about the account a single sign-on opened a session for. */
export interface OidcWho {
  email: string;
  name: string;
  role: string;
}

const FRAGMENT = "#oidc=";

const ERROR_TEXT: Record<string, string> = {
  not_allowed: "This account is not allowed to sign in here.",
  failed: "The sign-in could not be completed. Try again, or use your password.",
};

/** The account in the `#oidc=` fragment the callback redirects with, or null for any other hash. */
export function readFragment(hash: string): OidcWho | null {
  if (!hash.startsWith(FRAGMENT)) return null;
  try {
    const base64 = hash.slice(FRAGMENT.length).replace(/-/g, "+").replace(/_/g, "/");
    const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
    const who = JSON.parse(new TextDecoder().decode(bytes));
    if (typeof who?.email !== "string" || who.email === "") return null;
    return {
      email: who.email,
      name: typeof who.name === "string" && who.name !== "" ? who.name : who.email,
      role: typeof who.role === "string" ? who.role : "",
    };
  } catch {
    return null;
  }
}

/** The record the app keeps about its user, with the fields a password sign-in writes. */
export function userInfoOf(who: OidcWho, nowMs = Date.now()) {
  const [given, ...family] = who.name.split(" ");
  return {
    given_name: given,
    family_name: family.join(" "),
    name: who.name,
    email: who.email,
    role: who.role,
    auth_time: Math.floor(nowMs / 1000),
    exp: Math.floor((nowMs + 1000 * 60 * 60 * 24 * 30) / 1000),
  };
}

/** The message for an `oidc_error` code; an unknown code reads as a plain failure. */
export function errorText(code: string | null): string | null {
  if (code === null || code === "") return null;
  return ERROR_TEXT[code] ?? ERROR_TEXT.failed;
}
