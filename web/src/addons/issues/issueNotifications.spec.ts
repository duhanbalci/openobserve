// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

import { describe, expect, it } from "vitest";
import { destinationChoices, settingsSummary } from "./issueNotifications";

describe("issue notification settings", () => {
  it("offers the organization's destinations by name, in order", () => {
    expect(destinationChoices([{ name: "telegram" }, { name: "mail" }], [])).toEqual([
      "mail",
      "telegram",
    ]);
  });

  it("keeps a saved destination that no longer exists, once", () => {
    expect(destinationChoices([{ name: "telegram" }], ["gone", "telegram"])).toEqual([
      "gone",
      "telegram",
    ]);
  });

  it("ignores rows without a name and a response that is not a list", () => {
    expect(destinationChoices([{ name: "" }, {}, null, { name: "a" }], [])).toEqual(["a"]);
    expect(destinationChoices({ message: "error" }, ["a"])).toEqual(["a"]);
  });

  it("says who is told about what", () => {
    expect(
      settingsSummary({ destinations: ["telegram", "mail"], on_new: true, on_regression: true }),
    ).toBe("New issues and regressions go to telegram, mail");
    expect(
      settingsSummary({ destinations: ["telegram"], on_new: false, on_regression: true }),
    ).toBe("Regressions go to telegram");
  });

  it("says nobody is told without a destination or without an event", () => {
    expect(settingsSummary({ destinations: [], on_new: true, on_regression: true })).toBe(
      "Nobody is told about issues",
    );
    expect(settingsSummary({ destinations: ["a"], on_new: false, on_regression: false })).toBe(
      "Nobody is told about issues",
    );
  });
});
