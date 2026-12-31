// Copyright 2026 OpenObserve Inc.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

import useIngestionRoutes from "./shared/useIngestionRoutes";
import {
  useAIObservabilityShellRoute,
  useAIObservabilityExtraRoutes,
} from "./shared/useAIObservabilityRoutes";

const useOSRoutes = () => {
  const parentRoutes: any = [];

  // Same AI Observability route table as the enterprise router; on OSS `withFeatureGate`
  // sends every section except LLM Insights and Sessions to the not-found page.
  const homeChildRoutes: any[] = [
    ...useIngestionRoutes(),
    useAIObservabilityShellRoute(),
    ...useAIObservabilityExtraRoutes(),
    // Fork (2026-12-11): pages of the addons crate, which is not part of upstream.
    {
      path: "issues",
      name: "addonIssues",
      component: () => import("@/addons/issues/IssuesPage.vue"),
    },
    {
      path: "issues/:id",
      name: "addonIssue",
      component: () => import("@/addons/issues/IssuePage.vue"),
    },
  ];

  return { parentRoutes, homeChildRoutes };
};

export default useOSRoutes;
