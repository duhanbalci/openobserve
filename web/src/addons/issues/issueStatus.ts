// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

import type { BadgeVariant } from "@/lib/core/Badge/OBadge.types";

import type { IssueStatus } from "./issuesService";

export const STATUS_LABELS: Record<IssueStatus, string> = {
  unresolved: "Unresolved",
  resolved: "Resolved",
  ignored: "Ignored",
};

export const STATUS_VARIANTS: Record<IssueStatus, BadgeVariant> = {
  unresolved: "warning-soft",
  resolved: "success-soft",
  ignored: "default-soft",
};
