// This file is part of a fork of OpenObserve and is not part of the upstream project.
// Licensed under the GNU Affero General Public License, version 3 or later.

import http from "@/services/http";

export type IssueStatus = "unresolved" | "resolved" | "ignored";

/** Timestamps are Unix microseconds. */
export interface Issue {
  id: string;
  org_id: string;
  stream_name: string;
  fingerprint: string;
  title: string;
  culprit: string;
  status: IssueStatus;
  first_seen: number;
  last_seen: number;
  event_count: number;
  resolved_at: number | null;
  resolved_by: string | null;
  regressed_at: number | null;
}

export interface IssueList {
  list: Issue[];
  total: number;
}

const issuesService = {
  list: (org: string, status: IssueStatus | null, limit = 500) =>
    http().get<IssueList>(`/api/${org}/addons/issues`, {
      params: { status: status ?? undefined, limit },
    }),
  get: (org: string, id: string) => http().get<Issue>(`/api/${org}/addons/issues/${id}`),
  setStatus: (org: string, id: string, status: IssueStatus) =>
    http().patch<Issue>(`/api/${org}/addons/issues/${id}`, { status }),
};

export default issuesService;
