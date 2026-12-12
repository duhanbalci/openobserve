// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

import http from "@/services/http";

/** Who an organization tells about its issues, and about which events. */
export interface IssueNotificationSettings {
  /** Names of alert destinations. Empty: nothing is sent. */
  destinations: string[];
  on_new: boolean;
  on_regression: boolean;
}

export const issueNotificationsService = {
  get: (org: string) =>
    http().get<IssueNotificationSettings>(`/api/${org}/addons/issue_notifications`),
  set: (org: string, settings: IssueNotificationSettings) =>
    http().put<IssueNotificationSettings>(`/api/${org}/addons/issue_notifications`, settings),
  destinations: (org: string) =>
    http().get(
      `/api/${org}/alerts/destinations?page_num=1&page_size=100000&sort_by=name&desc=false&module=alert`,
    ),
};

/**
 * The names a person can choose from: the organization's alert destinations, plus any saved name
 * that no longer exists, so opening and saving the dialog never drops a choice silently.
 */
export function destinationChoices(listed: unknown, saved: readonly string[]): string[] {
  const rows = Array.isArray(listed) ? listed : [];
  const names = rows
    .map((row) => (row && typeof row === "object" ? (row as { name?: unknown }).name : row))
    .filter((name): name is string => typeof name === "string" && name.trim() !== "");
  return [...new Set([...names, ...saved])].sort((a, b) => a.localeCompare(b));
}

/** One line that says what the settings do, for the button's tooltip and the dialog. */
export function settingsSummary(settings: IssueNotificationSettings): string {
  if (!settings.destinations.length) return "Nobody is told about issues";
  const events = [
    settings.on_new ? "new issues" : "",
    settings.on_regression ? "regressions" : "",
  ].filter(Boolean);
  if (!events.length) return "Nobody is told about issues";
  return `${events.join(" and ")} go to ${settings.destinations.join(", ")}`.replace(/^./, (c) =>
    c.toUpperCase(),
  );
}
