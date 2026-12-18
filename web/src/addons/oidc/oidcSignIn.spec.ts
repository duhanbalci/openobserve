// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

import { describe, expect, it } from "vitest";
import { errorText, readFragment, userInfoOf } from "./oidcSignIn";

function fragment(value: unknown): string {
  const bytes = new TextEncoder().encode(JSON.stringify(value));
  const base64 = btoa(String.fromCharCode(...bytes));
  return "#oidc=" + base64.replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

describe("oidc sign-in", () => {
  it("reads the account the callback hands over", () => {
    const who = readFragment(
      fragment({ email: "ada@example.com", name: "Ada Lovelace", role: "admin" }),
    );
    expect(who).toEqual({ email: "ada@example.com", name: "Ada Lovelace", role: "admin" });
  });

  it("keeps names outside ASCII intact", () => {
    const who = readFragment(
      fragment({ email: "a@example.com", name: "Ayşe Öztürk", role: "admin" }),
    );
    expect(who?.name).toBe("Ayşe Öztürk");
  });

  it("shows the email when the provider sent no name", () => {
    expect(readFragment(fragment({ email: "a@example.com" }))).toEqual({
      email: "a@example.com",
      name: "a@example.com",
      role: "",
    });
  });

  it("takes nothing from another hash or a broken one", () => {
    expect(readFragment("")).toBeNull();
    expect(readFragment("#id_token=abc")).toBeNull();
    expect(readFragment("#oidc=not-base64!")).toBeNull();
    expect(readFragment(fragment({ name: "No Email" }))).toBeNull();
    expect(readFragment(fragment("just a string"))).toBeNull();
  });

  it("builds the user record a password sign-in would", () => {
    const info = userInfoOf(
      { email: "ada@example.com", name: "Ada King Lovelace", role: "admin" },
      1_000_000,
    );
    expect(info).toEqual({
      given_name: "Ada",
      family_name: "King Lovelace",
      name: "Ada King Lovelace",
      email: "ada@example.com",
      role: "admin",
      auth_time: 1000,
      exp: 1000 + 60 * 60 * 24 * 30,
    });
  });

  it("explains a refused sign-in without naming the reason in detail", () => {
    expect(errorText(null)).toBeNull();
    expect(errorText("")).toBeNull();
    expect(errorText("not_allowed")).toContain("not allowed");
    expect(errorText("failed")).toContain("could not be completed");
    expect(errorText("anything-else")).toBe(errorText("failed"));
  });
});
